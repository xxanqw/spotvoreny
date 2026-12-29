use crate::{engine, model::Repeat};
use anyhow::{Result, ensure};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{
    net::{IpAddr, SocketAddr},
    path::Path,
    time::{Duration, Instant},
};
use tokio_tungstenite::{connect_async, tungstenite::Message};

pub enum Control {
    Stop(std::sync::mpsc::Sender<()>),
    Update,
    Key(String),
    Restart,
    Playing(bool),
    Visualize(Option<u16>),
    SourceVolume(u8),
}
pub enum Event {
    KeyResult(Result<(), &'static str>),
    Offline,
    Frame(Value),
    Notice(String),
    Version(String),
}
pub struct Link {
    pub engine: flume::Sender<Control>,
    pub socket: flume::Sender<Value>,
}
#[derive(Default)]
pub struct Status {
    pub connected: bool,
    pub logged_in: bool,
    pub active: bool,
    pub idle: bool,
    pub buffering: Option<Instant>,
    pub stalled: bool,
    pub name: String,
    pub quality: String,
    pub version: String,
    pub context: String,
    pub clock: Option<(Instant, f64, f64)>,
    pub playback_speed: Option<f64>,
}
impl Status {
    pub fn set_buffering(&mut self, waiting: bool) {
        if waiting {
            self.buffering.get_or_insert_with(Instant::now);
        } else {
            self.buffering = None;
            self.stalled = false;
        }
    }

    pub fn check_stall(&mut self, now: Instant) -> bool {
        if !self.stalled
            && self
                .buffering
                .is_some_and(|start| now.saturating_duration_since(start) >= Duration::from_secs(5))
        {
            self.stalled = true;
            return true;
        }
        false
    }

    // A paused position reports zero speed. Keep the requested podcast
    // speed across a seek and the initial resume event without a position.
    pub fn rate(&self) -> f64 {
        self.clock
            .map(|(_, _, rate)| rate)
            .filter(|rate| *rate > 0.)
            .or(self.playback_speed)
            .unwrap_or(1.)
    }

    pub fn sync(&mut self, pos: &Value) {
        if let Some(ms) = pos["position_ms"].as_f64() {
            let speed = pos["speed"]
                .as_f64()
                .unwrap_or_else(|| self.rate())
                .clamp(0., 4.);
            if speed > 0. {
                self.playback_speed = Some(speed);
            }
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            let latency = now
                .saturating_sub(pos["timestamp_ms"].as_u64().unwrap_or(now))
                .min(86_400_000);
            self.clock = Some((Instant::now(), (ms + latency as f64 * speed) / 1000., speed));
        }
    }
    pub fn seconds(&self, playing: bool) -> Option<u32> {
        self.millis(playing).map(|ms| (ms / 1000) as u32)
    }
    pub fn millis(&self, playing: bool) -> Option<u64> {
        self.clock.map(|(at, offset, rate)| {
            ((offset
                + if playing {
                    at.elapsed().as_secs_f64() * rate
                } else {
                    0.
                })
                * 1000.) as u64
        })
    }
}
pub fn command(name: &str) -> Value {
    json!({"type":"command","command":name})
}
pub fn with(name: &str, key: &str, v: impl Into<Value>) -> Value {
    let mut msg = command(name);
    msg[key] = v.into();
    msg
}
pub fn repeat(mode: Repeat) -> [Value; 2] {
    let context = |on: bool| with("set_repeat_context", "enabled", on);
    let track = |on: bool| with("set_repeat_track", "enabled", on);
    match mode {
        Repeat::All => [track(false), context(true)],
        Repeat::One => [context(false), track(true)],
        Repeat::Off => [track(false), context(false)],
    }
}
fn read_endpoint(dir: &Path) -> Option<SocketAddr> {
    let addr: IpAddr = match std::fs::read_to_string(dir.join("ws.addr")) {
        Ok(s) => s.trim().parse().ok()?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "127.0.0.1".parse().ok()?,
        _ => return None,
    };
    let port = std::fs::read_to_string(dir.join("ws.port"))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    (addr.is_loopback() && port != 0).then_some(SocketAddr::new(addr, port))
}
// Managed Soloist stores its Connect UUID alongside ws.port. A custom
// endpoint may refer to another instance, so resolve that one via Connect.
pub fn device_id() -> Option<String> {
    if std::env::var_os("SPOTVORENY_SOLOIST_ADDR").is_some() {
        return None;
    }
    let dir = engine::directory();
    let data = if dir.join("enabled").exists() {
        dir.join("data")
    } else {
        engine::data_root().join("soloist")
    };
    let raw = std::fs::read_to_string(data.join(".device_id")).ok()?;
    let id = raw.trim();
    (id.len() == 36
        && id.bytes().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        }))
    .then(|| id.into())
}
fn endpoint() -> Option<SocketAddr> {
    if let Ok(value) = std::env::var("SPOTVORENY_SOLOIST_ADDR") {
        return value
            .parse::<SocketAddr>()
            .ok()
            .filter(|addr| addr.ip().is_loopback() && addr.port() != 0);
    }
    let dir = engine::directory();
    if dir.join("enabled").exists() {
        return read_endpoint(&dir.join("data"));
    }
    read_endpoint(&engine::data_root().join("soloist"))
        .or_else(|| Some(([127, 0, 0, 1], 9090).into()))
}
async fn connected(
    addr: SocketAddr,
    commands: &flume::Receiver<Value>,
    events: &flume::Sender<Event>,
    engine: &flume::Sender<Control>,
) -> Result<()> {
    let (mut ws, _) = tokio::time::timeout(
        Duration::from_secs(4),
        connect_async(format!("ws://{addr}")),
    )
    .await??;
    let mut last = Instant::now();
    let mut heartbeat = tokio::time::interval(Duration::from_secs(15));
    heartbeat.tick().await;
    let mut authenticated = false;
    // Never replay commands that were queued during a disconnection.
    while commands.try_recv().is_ok() {}
    loop {
        tokio::select! {
            _=heartbeat.tick()=>{
                ensure!(last.elapsed()<Duration::from_secs(40),"Soloist timed out");
                ws.send(Message::Ping(Default::default())).await?;
            }
            msg=commands.recv_async()=>{
                let Ok(msg)=msg else{break};
                if authenticated{ws.send(Message::text(msg.to_string())).await?;}
            }
            frame=ws.next()=>{
                let Some(frame)=frame else{break};
                let frame=frame?;last=Instant::now();
                match frame{
                    Message::Text(data)=>{
                        let v:Value=serde_json::from_str(&data)?;
                        // Use the level Soloist has applied, including changes from Connect.
                        if let Some(percent) = v["volume"].as_f64() {
                            let _ = engine.send(Control::SourceVolume(percent.round().clamp(0., 100.) as u8));
                        }
                        match v["type"].as_str(){
                            Some("auth_state")=>{
                                authenticated=v["logged_in"].as_bool().unwrap_or(false);
                                if authenticated{
                                    for name in ["get_state","get_queue"]{ws.send(Message::text(command(name).to_string())).await?;}
                                }
                            }
                            Some("playback_changed"|"playback_state")=>{let _=engine.send(Control::Playing(v["status"]=="playing"||v["status"]=="buffering"));}
                            _=>{}
                        }
                        if events.send_async(Event::Frame(v)).await.is_err(){break}
                    }
                    Message::Close(_)=>break,
                    Message::Ping(_)=>ws.flush().await?,
                    _=>{}
                }
            }
        }
    }
    Ok(())
}
pub fn start() -> (Link, flume::Receiver<Event>, crate::visualizer::Audio) {
    let (frames, audio) = tokio::sync::watch::channel(None);
    let (engine, control) = flume::unbounded();
    let (socket, commands) = flume::bounded(256);
    let (events, rx) = flume::unbounded();
    let tx = engine.clone();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("Soloist runtime");
        rt.block_on(async move {
            tokio::spawn(engine::run(control, events.clone(), frames));
            while !commands.is_disconnected() {
                if let Some(addr) = endpoint() {
                    let _ = connected(addr, &commands, &events, &tx).await;
                }
                let _ = tx.send(Control::Playing(false));
                let _ = tx.send(Control::SourceVolume(100));
                if events.send(Event::Offline).is_err() {
                    break;
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        });
    });
    (Link { engine, socket }, rx, audio)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeat_order() {
        let [a, b] = repeat(Repeat::One);
        assert_eq!(
            a,
            json!({"type":"command","command":"set_repeat_context","enabled":false})
        );
        assert_eq!(b["command"], "set_repeat_track");
        assert_eq!(b["enabled"], true);
    }
    #[test]
    fn loopback_only() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("ws.port"), "4512\n").unwrap();
        std::fs::write(dir.path().join("ws.addr"), "0.0.0.0").unwrap();
        assert_eq!(read_endpoint(dir.path()), None);
        std::fs::write(dir.path().join("ws.addr"), "127.0.0.1").unwrap();
        assert_eq!(read_endpoint(dir.path()).unwrap().port(), 4512);
    }
    #[tokio::test]
    async fn handshake_and_playback_command() {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = server.local_addr().unwrap();
        let (commands, rx) = flume::bounded(10);
        let (tx, events) = flume::unbounded();
        let (engine, controls) = flume::unbounded();
        commands.send(command("skip_prev")).unwrap();
        let client = tokio::spawn(async move { connected(addr, &rx, &tx, &engine).await });
        tokio::time::timeout(Duration::from_secs(5), async {
            let (socket, _) = server.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(socket).await.unwrap();
            let auth = json!({"type":"auth_state","logged_in":true});
            socket.send(Message::text(auth.to_string())).await.unwrap();
            assert!(matches!(events.recv_async().await,Ok(Event::Frame(v)) if v==auth));
            commands.send(with("seek", "position_ms", 15000)).unwrap();
            for expected in [
                command("get_state"),
                command("get_queue"),
                with("seek", "position_ms", 15000),
            ] {
                let msg = socket.next().await.unwrap().unwrap();
                assert_eq!(
                    serde_json::from_str::<Value>(msg.to_text().unwrap()).unwrap(),
                    expected
                );
            }
            for (kind, percent) in [("playback_state", 42), ("volume_changed", 1), ("volume_changed", 0)] {
                let event = json!({"type":kind, "volume":percent});
                socket.send(Message::text(event.to_string())).await.unwrap();
                assert!(matches!(controls.recv_async().await, Ok(Control::SourceVolume(v)) if v == percent));
                if kind == "playback_state" {
                    assert!(matches!(controls.recv_async().await, Ok(Control::Playing(false))));
                }
                assert!(matches!(events.recv_async().await,Ok(Event::Frame(v)) if v==event));
            }
            socket.close(None).await.unwrap();
            client.await.unwrap().unwrap()
        })
        .await
        .unwrap()
    }
}
