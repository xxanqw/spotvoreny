//! User-supplied credentials for Web API calls. The optional librespot
//! streaming grant uses its own public PKCE client and no app secret.
use oauth2::{
    AuthType, AuthUrl, AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointNotSet,
    EndpointSet, RedirectUrl, RefreshToken, Scope, TokenUrl,
    basic::{BasicClient, BasicTokenResponse},
};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use std::{
    net::{IpAddr, SocketAddr},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    time::timeout,
};

pub const DEFAULT_URI: &str = "http://127.0.0.1:8888/callback";
// Deliberately distinct from the old keyring entries for the built-in client ID.
pub const KEYRING: &str = "https://accounts.spotify.com/spotvoreny/web-api/v1";
const SCOPES: &str = "user-read-playback-state user-modify-playback-state playlist-read-private playlist-read-collaborative user-library-read user-library-modify playlist-modify-public playlist-modify-private user-read-recently-played user-top-read user-follow-read user-follow-modify";
const BAD_URI: &str = "Вкажи http://127.0.0.1:порт/шлях або http://[::1]:порт/шлях";
const EXCHANGE: &str = "Spotify відхилив запит. Перевір Client ID, Client Secret і Redirect URI.";
type OAuthClient =
    BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet>;
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum SessionIssue {
    Offline,
    SignIn(&'static str),
}

impl SessionIssue {
    pub fn message(self) -> &'static str {
        match self {
            Self::Offline => "Немає зв’язку зі Spotify. Повторюємо підключення автоматично.",
            Self::SignIn(msg) => msg,
        }
    }
}

// No Debug: the secret and refresh token must never end up in diagnostics.
#[derive(Serialize, Deserialize, Clone)]
pub struct Login {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playback: Option<librespot_core::authentication::Credentials>,
    pub client_id: String,
    secret: String,
    pub redirect: String,
    pub refresh: Option<String>,
}
impl Login {
    pub fn new(id: &str, secret: &str, redirect: &str) -> Result<Self> {
        let settings = Self {
            playback: None,
            client_id: id.trim().into(),
            secret: secret.trim().into(),
            redirect: redirect.trim().into(),
            refresh: None,
        };
        settings.validate()?;
        Ok(settings)
    }
    pub fn validate(&self) -> Result<SocketAddr> {
        if self.client_id.len() != 32 || !self.client_id.bytes().all(|c| c.is_ascii_alphanumeric())
        {
            return Err("Перевір Client ID у Spotify Dashboard.");
        }
        if self.secret.is_empty()
            || self.secret.len() > 512
            || !self.secret.bytes().all(|b| b.is_ascii_graphic())
        {
            return Err("Введи Client Secret із налаштувань застосунку.");
        }
        let url = Url::parse(&self.redirect).map_err(|_| BAD_URI)?;
        let ip: IpAddr = url
            .host_str()
            .ok_or(BAD_URI)?
            .trim_matches(&['[', ']'][..])
            .parse()
            .map_err(|_| BAD_URI)?;
        let port = url.port().filter(|v| *v != 0).ok_or(BAD_URI)?;
        if !ip.is_loopback()
            || url.scheme() != "http"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.as_str() != self.redirect
        {
            return Err(BAD_URI);
        }
        Ok(SocketAddr::new(ip, port))
    }
    fn client(&self) -> Result<OAuthClient> {
        self.validate()?;
        Ok(BasicClient::new(ClientId::new(self.client_id.clone()))
            .set_client_secret(ClientSecret::new(self.secret.clone()))
            .set_auth_type(AuthType::BasicAuth)
            .set_auth_uri(
                AuthUrl::new("https://accounts.spotify.com/authorize".into()).expect("static URL"),
            )
            .set_token_uri(
                TokenUrl::new("https://accounts.spotify.com/api/token".into()).expect("static URL"),
            )
            .set_redirect_uri(RedirectUrl::new(self.redirect.clone()).map_err(|_| BAD_URI)?))
    }
    pub async fn token(
        &self,
        http: &Client,
    ) -> std::result::Result<BasicTokenResponse, SessionIssue> {
        use oauth2::{RequestTokenError, basic::BasicErrorResponseType::*};
        let client = self.client().map_err(SessionIssue::SignIn)?;
        if let Some(value) = &self.refresh {
            return client
                .exchange_refresh_token(&RefreshToken::new(value.clone()))
                .request_async(http)
                .await
                .map_err(|error| match error {
                    RequestTokenError::ServerResponse(e) => match e.error() {
                        InvalidGrant => SessionIssue::SignIn(
                            "Spotify відкликав або завершив сеанс. Увійди знову.",
                        ),
                        InvalidClient | UnauthorizedClient => SessionIssue::SignIn(
                            "Перевір Client ID і Client Secret у Spotify Dashboard.",
                        ),
                        _ => SessionIssue::Offline,
                    },
                    _ => SessionIssue::Offline,
                });
        }
        self.browser_token(http, client)
            .await
            .map_err(SessionIssue::SignIn)
    }

    async fn browser_token(
        &self,
        http: &Client,
        client: OAuthClient,
    ) -> Result<BasicTokenResponse> {
        let addr = self.validate()?;
        let listener = TcpListener::bind(addr)
            .await
            .map_err(|_| "Порт Redirect URI недоступний. Зміни порт тут і в Dashboard.")?;
        let (url, state) = authorize(&client);
        let opened = tokio::task::spawn_blocking(move || open::that(url.as_str())).await;
        if !matches!(opened, Ok(Ok(()))) {
            return Err("Не вдалося відкрити браузер.");
        }
        let uri = Url::parse(&self.redirect).map_err(|_| BAD_URI)?;
        let code = timeout(
            Duration::from_secs(180),
            wait_for_code(listener, uri.path(), state.secret()),
        )
        .await
        .map_err(|_| "Час входу минув. Звір Redirect URI із Dashboard.")??;
        client
            .exchange_code(code)
            .request_async(http)
            .await
            .map_err(|_| EXCHANGE)
    }
}
const SESSION_CALLBACK: &str = "http://127.0.0.1:8898/login";
fn session_client() -> OAuthClient {
    BasicClient::new(ClientId::new(
        librespot_core::config::SessionConfig::default().client_id,
    ))
    .set_auth_type(AuthType::RequestBody)
    .set_auth_uri(
        AuthUrl::new("https://accounts.spotify.com/authorize".into()).expect("static URL"),
    )
    .set_token_uri(
        TokenUrl::new("https://accounts.spotify.com/api/token".into()).expect("static URL"),
    )
    .set_redirect_uri(RedirectUrl::new(SESSION_CALLBACK.into()).expect("static URL"))
}
fn session_authorization(client: &OAuthClient) -> (Url, CsrfToken, oauth2::PkceCodeVerifier) {
    let (challenge, verifier) = oauth2::PkceCodeChallenge::new_random_sha256();
    let (url, state) = client
        .authorize_url(CsrfToken::new_random)
        .add_scope(Scope::new("streaming".into()))
        .set_pkce_challenge(challenge)
        .add_extra_param("show_dialog", "true")
        .url();
    (url, state, verifier)
}
pub async fn authorize_session(http: &Client) -> Result<String> {
    use oauth2::TokenResponse;
    let listener = TcpListener::bind("127.0.0.1:8898")
        .await
        .map_err(|_| "Порт 8898 зайнятий")?;
    let client = session_client();
    let (url, state, verifier) = session_authorization(&client);
    if !matches!(
        tokio::task::spawn_blocking(move || open::that(url.as_str())).await,
        Ok(Ok(()))
    ) {
        return Err("Не вдалося відкрити браузер.");
    }
    let code = timeout(
        Duration::from_secs(180),
        wait_for_code(listener, "/login", state.secret()),
    )
    .await
    .map_err(|_| "Час входу минув.")??;
    let token = client
        .exchange_code(code)
        .set_pkce_verifier(verifier)
        .request_async(http)
        .await
        .map_err(|_| "Spotify відхилив запит librespot.")?;
    Ok(token.access_token().secret().clone())
}

fn authorize(client: &OAuthClient) -> (Url, CsrfToken) {
    client
        .authorize_url(CsrfToken::new_random)
        .add_scopes(SCOPES.split_whitespace().map(|s| Scope::new(s.into())))
        .url()
}
fn callback(line: &str, path: &str, state: &str) -> Option<String> {
    let target = line.strip_prefix("GET ")?.split_whitespace().next()?;
    let (actual, query) = target.split_once('?')?;
    if actual != path {
        return None;
    }
    let mut url = Url::parse("http://127.0.0.1/").ok()?;
    url.set_query(Some(query));
    let mut received = None;
    let mut code = None;
    let mut denied = false;
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "state" => {
                if received.replace(value).is_some() {
                    return None;
                }
            }
            "code" => {
                if code.replace(value.into_owned()).is_some() {
                    return None;
                }
            }
            "error" => denied = true,
            _ => (),
        }
    }
    if received.as_deref() != Some(state) {
        return None;
    }
    if denied { Some(String::new()) } else { code }
}
async fn wait_for_code(
    listener: TcpListener,
    path: &str,
    state: &str,
) -> Result<AuthorizationCode> {
    loop {
        let (mut stream, _) = listener
            .accept()
            .await
            .map_err(|_| "Помилка локального з’єднання.")?;
        let mut line = String::new();
        if let Ok(Ok(_)) = timeout(
            Duration::from_secs(3),
            BufReader::new((&mut stream).take(8192)).read_line(&mut line),
        )
        .await
            && let Some(code) = callback(&line, path, state)
        {
            let _=stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nConnection: close\r\n\r\nReturn to Spotvoreny.").await;
            if code.is_empty() {
                return Err("Вхід у Spotify скасовано.");
            }
            return Ok(AuthorizationCode::new(code));
        }
        let _ = stream
            .write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n")
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separate_streaming_consent() {
        let (url, state, _) = session_authorization(&session_client());
        let params: std::collections::HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(params["scope"], "streaming");
        assert_eq!(params["code_challenge_method"], "S256");
        assert_eq!(params["state"], state.secret().as_str());
        assert_eq!(params["redirect_uri"], SESSION_CALLBACK);
        assert!(!params.contains_key("client_secret"));
    }
    use oauth2::{HttpRequest, HttpResponse, TokenResponse};
    use tokio::{io::AsyncReadExt, net::TcpStream};
    const ID: &str = "0123456789abcdef0123456789abcdef";
    const LOCAL: &str = "http://127.0.0.1:9812/custom/path";
    #[test]
    fn credentials_and_redirect_are_required() {
        assert!(Login::new("", "test", LOCAL).is_err());
        assert!(Login::new(ID, " ", LOCAL).is_err());
        for uri in [
            "http://localhost:8888/login",
            "http://127.0.0.1/login",
            "http://127.0.0.1:0/callback",
            "http://0.0.0.0:8888/login",
            "http://127.0.0.1:8888/login?extra=1",
            "http://example.org:9000/cb",
            "http://user@127.0.0.1:8888/login",
        ] {
            assert!(Login::new(ID, "test", uri).is_err(), "{uri}")
        }
        let v6 = Login::new(ID, "test", "http://[::1]:8899/return").unwrap();
        assert_eq!(v6.validate().unwrap(), "[::1]:8899".parse().unwrap());
        assert_eq!(
            Login::new(ID, "test", LOCAL)
                .unwrap()
                .validate()
                .unwrap()
                .port(),
            9812
        )
    }
    #[tokio::test]
    async fn uses_personal_web_app_for_authorization_exchange_and_refresh() {
        let settings = Login::new(ID, "test-secret", LOCAL).unwrap();
        let client = settings.client().unwrap();
        let (url, state) = authorize(&client);
        let q = url
            .query_pairs()
            .collect::<std::collections::HashMap<_, _>>();
        assert_eq!(
            url.origin().ascii_serialization(),
            "https://accounts.spotify.com"
        );
        assert_eq!(q["response_type"], "code");
        for scope in [
            "user-read-playback-state",
            "user-modify-playback-state",
            "user-top-read",
            "user-follow-read",
            "user-follow-modify",
        ] {
            assert!(q["scope"].split_whitespace().any(|value| value == scope))
        }
        assert_eq!(q["client_id"], ID);
        assert_eq!(q["redirect_uri"], LOCAL);
        assert_eq!(q["state"], *state.secret());
        assert!(!url.as_str().contains("test-secret"));
        let http = |request: HttpRequest| async move {
            assert_eq!(request.uri(), "https://accounts.spotify.com/api/token");
            assert_eq!(
                request.headers()["authorization"],
                "Basic MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY6dGVzdC1zZWNyZXQ="
            );
            let body = std::str::from_utf8(request.body()).unwrap();
            assert!(!body.contains("test-secret"));
            if body.contains("grant_type=authorization_code") {
                assert!(body.contains("code=abc"));
                assert!(
                    body.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A9812%2Fcustom%2Fpath")
                );
            } else {
                assert!(
                    body.contains("grant_type=refresh_token") && body.contains("refresh_token=xyz")
                );
            }
            Ok::<_,std::io::Error>(HttpResponse::new(br#"{"access_token":"access","token_type":"Bearer","refresh_token":"xyz","expires_in":3600}"#.to_vec()))
        };
        let token = client
            .exchange_code(AuthorizationCode::new("abc".into()))
            .request_async(&http)
            .await
            .unwrap();
        client
            .exchange_refresh_token(token.refresh_token().unwrap())
            .request_async(&http)
            .await
            .unwrap();
    }
    #[tokio::test]
    async fn callback_matches_path_and_state() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = listener.local_addr().unwrap();
        let server = tokio::spawn(wait_for_code(listener, "/custom/path", "right"));
        for (target, expected) in [
            ("/login?state=right&code=failed", "400"),
            ("/custom/path?state=wrong&code=fail", "400"),
            ("/custom/path?state=right&state=wrong&code=fail", "400"),
            ("/custom/path?state=right&code=abc%2B1", "200"),
        ] {
            let mut socket = TcpStream::connect(endpoint).await.unwrap();
            socket
                .write_all(format!("GET {target} HTTP/1.1\r\nHost: {endpoint}\r\n\r\n").as_bytes())
                .await
                .unwrap();
            let mut reply = String::new();
            timeout(Duration::from_secs(2), socket.read_to_string(&mut reply))
                .await
                .unwrap()
                .unwrap();
            assert!(reply.starts_with(&format!("HTTP/1.1 {expected}")));
        }
        assert_eq!(server.await.unwrap().unwrap().secret(), "abc+1");
    }
}
