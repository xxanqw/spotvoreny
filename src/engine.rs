//! Manage only our private Soloist install. An external daemon is never stopped or updated.
use super::soloist::{Control, Event};
use anyhow::{Context, Result, ensure};
use flate2::read::GzDecoder;
use std::{
    fs,
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::AsyncWriteExt,
    process::{Child, Command},
    time::timeout,
};

pub fn data_root() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_default()
}
pub fn directory() -> PathBuf {
    data_root().join("spotvoreny/soloist")
}
fn prepare(dir: &Path) -> Result<()> {
    ensure!(dir.is_absolute(), "XDG_DATA_HOME");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    Ok(())
}
const MAX: u64 = 128 * 1024 * 1024;
fn unpack(dir: &Path, data: &[u8]) -> Result<tempfile::NamedTempFile> {
    let mut archive = tar::Archive::new(GzDecoder::new(data).take(MAX));
    let mut out = tempfile::NamedTempFile::new_in(dir)?;
    let mut found = false;
    for entry in archive.entries()? {
        let mut entry = entry?;
        if entry.path()?.as_ref() != Path::new("soloist") {
            continue;
        }
        ensure!(
            !found && entry.header().entry_type().is_file() && entry.size() < MAX,
            "invalid executable"
        );
        let mut header = [0; 4];
        entry.read_exact(&mut header)?;
        ensure!(&header == b"\x7fELF", "not ELF");
        out.write_all(&header)?;
        std::io::copy(&mut entry, &mut out)?;
        found = true;
    }
    ensure!(found, "missing soloist");
    out.as_file()
        .set_permissions(fs::Permissions::from_mode(0o700))?;
    out.as_file().sync_all()?;
    Ok(out)
}
async fn version(path: &Path) -> Result<String> {
    let out = timeout(
        Duration::from_secs(8),
        Command::new(path)
            .arg("--version")
            .kill_on_drop(true)
            .output(),
    )
    .await??;
    let s = String::from_utf8(out.stdout)?;
    ensure!(
        out.status.success() && s.starts_with("soloist ") && s.contains("linux/"),
        "invalid Soloist build"
    );
    Ok(s.split_whitespace().nth(1).context("version")?.to_owned())
}
/// Verify the staged binary before the atomic rename. Never unpack arbitrary paths.
pub async fn update(dir: &Path) -> Result<Option<String>> {
    prepare(dir)?;
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "aarch64" => "arm64",
        "arm" => "arm32",
        _ => anyhow::bail!("unsupported architecture"),
    };
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(90))
        .build()?;
    let bin = dir.join("soloist");
    let tag_path = dir.join("etag");
    let mut req = client.get(format!(
        "https://soloist-builds.spotifycdn.com/soloist_release_{arch}.tar.gz"
    ));
    if bin.exists()
        && let Ok(tag) = fs::read_to_string(&tag_path)
    {
        req = req.header("If-None-Match", tag)
    }
    let mut resp = req.send().await?;
    if resp.status() == 304 {
        return Ok(None);
    }
    ensure!(resp.status() == 200, "CDN status");
    let tag = resp.headers().get("etag").cloned();
    // Some intermediaries return 200 even when the validator matches.
    if bin.exists()
        && let Some(tag) = &tag
        && fs::read(&tag_path).is_ok_and(|old| old == tag.as_bytes())
    {
        return Ok(None);
    }
    let mut data = vec![];
    while let Some(chunk) = resp.chunk().await? {
        ensure!(
            data.len() + chunk.len() <= 64 * 1024 * 1024,
            "oversized download"
        );
        data.extend_from_slice(&chunk);
    }
    let path = dir.to_owned();
    let staged = tokio::task::spawn_blocking(move || unpack(&path, &data))
        .await??
        .into_temp_path();
    let v = version(&staged).await?;
    if bin.is_file() {
        let old = dir.join("previous");
        let _ = fs::remove_file(&old);
        fs::hard_link(&bin, old)?;
    }
    staged.persist(&bin)?;
    if let Some(tag) = tag {
        let _ = fs::write(tag_path, tag.as_bytes());
    }
    Ok(Some(v))
}
pub fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 4096 && !key.contains(char::is_whitespace)
}
async fn setup(dir: &Path, key: &str) -> Result<()> {
    let key = key.trim();
    ensure!(valid_key(key), "invalid key");
    let mut child = Command::new(dir.join("soloist"))
        .arg("setup-api-key")
        .arg("--data-dir")
        .arg(dir.join("data"))
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let mut stdin = child.stdin.take().context("stdin")?;
    stdin.write_all(key.as_bytes()).await?;
    stdin.write_all(b"\n").await?;
    drop(stdin);
    ensure!(
        timeout(Duration::from_secs(10), child.wait())
            .await??
            .success(),
        "key not saved"
    );
    fs::write(dir.join("enabled"), "1")?;
    Ok(())
}
fn launch(dir: &Path) -> Result<Child> {
    Ok(Command::new(dir.join("soloist"))
        .args([
            "--device-name",
            "Spotvoreny",
            "--integrator-name",
            "Spotvoreny",
            "--ws",
            "127.0.0.1:0",
            "--data-dir",
        ])
        .arg(dir.join("data"))
        .arg("--cache-dir")
        .arg(dir.join("cache"))
        .args(["--cache-size", "512"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?)
}
pub async fn run(
    rx: flume::Receiver<Control>,
    events: flume::Sender<Event>,
    frames: crate::visualizer::Publisher,
) {
    let mut visualize = false;
    let (gain, _) = tokio::sync::watch::channel(1.0);
    let mut monitor: Option<tokio::task::JoinHandle<()>> = None;
    let dir = directory();
    let marker = dir.join("enabled");
    let mut child: Option<Child> = None;
    let mut restart = marker.exists() && std::env::var_os("SPOTVORENY_SOLOIST_ADDR").is_none();
    let managed = restart;
    let mut staged = false;
    let mut expired = false;
    let mut playing = false;
    let mut checks = tokio::time::interval(Duration::from_secs(6 * 3600));
    let mut health = tokio::time::interval(Duration::from_secs(2));
    let (done, finish) = flume::bounded(1);
    let mut updating = false;
    let mut pending_key = None;
    let mut user_check = false;
    let note = |s: &str| {
        let _ = events.send(Event::Notice(s.to_owned()));
    };
    let key_result = |result| {
        let _ = events.send(Event::KeyResult(result));
    };
    loop {
        if restart && !playing {
            restart = false;
            if let Some(mut c) = child.take() {
                let _ = c.kill().await;
            }
            match launch(&dir) {
                Ok(c) => {
                    child = Some(c);
                    let _ = events.send(Event::Version(
                        version(&dir.join("soloist")).await.unwrap_or_default(),
                    ));
                }
                Err(_) => note("Не вдалося запустити Soloist"),
            }
        }
        if visualize && playing && (child.is_some() || !managed) {
            if monitor.is_none() {
                let pid = child.as_ref().and_then(Child::id);
                monitor = Some(tokio::spawn(crate::visualizer::monitor(
                    pid,
                    frames.clone(),
                    gain.subscribe(),
                )));
            }
        } else if let Some(task) = monitor.take() {
            task.abort();
            frames.send_replace(None);
        }
        let mut check = false;
        tokio::select! {
            msg=rx.recv_async()=>match msg{
                Ok(Control::Stop(ack))=>{if let Some(mut c)=child.take(){let _=c.kill().await;}let _=ack.send(());break},
                Ok(Control::Playing(value))=>playing=value,
                Ok(Control::Visualize(on))=>visualize=on,
                Ok(Control::SourceVolume(percent))=>{
                    gain.send_replace(crate::visualizer::meter_gain(percent));
                }
                Ok(Control::Update)=>{user_check=true;check=true;}
                Ok(Control::Key(key))=>{
                    if !valid_key(key.trim()) {key_result(Err("Перевір API-ключ Soloist"));continue}
                    pending_key=Some(key);user_check=true;check=true;
                }
                Ok(Control::Restart)=>{playing=false;restart=true;}
                Err(_)=>break
            },
            _=health.tick()=>{
                if let Some(c)=child.as_mut() && let Ok(Some(status))=c.try_wait(){
                    child=None;playing=false;
                    if status.code()==Some(10){
                        if !expired{check=true;expired=true;}
                        note("Версія Soloist застаріла. Потрібне оновлення.");
                    }else if staged&&!status.success()&&dir.join("previous").is_file(){
                        staged=false;
                        if fs::rename(dir.join("previous"),dir.join("soloist")).is_ok(){
                            let _=fs::remove_file(dir.join("etag"));restart=true;
                            note("Відновлено попередню версію Soloist");
                        }
                    }else{note("Soloist зупинено. Перевір ключ або перезапусти рушій.")}
                }
            },
            _=checks.tick()=>{check=managed||child.is_some();}
            result=finish.recv_async()=>{
                updating=false;
                match result{
                    Ok(Ok(Some(v)))=>{
                        expired=false;
                        staged=true;
                        if marker.exists(){restart=true;}
                        note(&format!("Soloist {v} встановлено{}",if playing{" · перезапуск після паузи"}else{""}));
                    }
                    Ok(Ok(None))=>if user_check{note("Soloist актуальний")},
                    _=>note("Не вдалося перевірити оновлення Soloist")
                }
                user_check=false;
                if let Some(key)=pending_key.take(){
                    if !dir.join("soloist").exists(){key_result(Err("Не вдалося завантажити Soloist. Перевір з’єднання."));continue}
                    if let Some(mut c)=child.take(){let _=c.kill().await;}
                    playing=false;
                    key_result(setup(&dir,&key).await.map_err(|_| "Soloist не прийняв ключ. Перевір його та спробуй ще раз."));
                    restart=marker.exists();
                }
            }
        }
        if check && !updating {
            updating = true;
            let tx = done.clone();
            let root = dir.clone();
            tokio::spawn(async move {
                let _ = tx.send(update(&root).await);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    #[ignore = "downloads the official Linux archive and checks its version"]
    async fn official_archive() {
        let dir = tempfile::tempdir().unwrap();
        let v = super::update(dir.path()).await.unwrap().unwrap();
        assert!(!v.is_empty());
        // A repeat check must leave the session directory untouched.
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        std::fs::write(data.join("sentinel"), b"session").unwrap();
        let second = super::update(dir.path()).await.unwrap();
        assert_eq!(std::fs::read(data.join("sentinel")).unwrap(), b"session");
        if dir.path().join("etag").exists() {
            assert!(second.is_none())
        }
        assert_eq!(
            super::version(&dir.path().join("soloist")).await.unwrap(),
            v
        );
    }
    #[test]
    fn bad_download_keeps_current() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("soloist");
        std::fs::write(&path, "previous").unwrap();
        assert!(super::unpack(dir.path(), b"invalid").is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "previous");
    }
}
