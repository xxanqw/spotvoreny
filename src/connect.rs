//! Spotify Connect discovery and explicitly targeted Web API commands.
//! Device IDs are ephemeral. Never persist them or retry a write on another device.
use crate::{
    account::{API, items, string},
    model::{Page, Repeat},
};
use reqwest::{Client, Method, RequestBuilder};
use serde_json::{Value, json};
use std::time::Instant;

#[derive(Clone, Debug)]
pub struct Output {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub active: bool,
    pub restricted: bool,
    pub volume: Option<u8>,
}
impl Output {
    pub fn parse(v: &Value) -> Self {
        let id = string(&v["id"]);
        Self {
            restricted: id.is_empty() || v["is_restricted"] == true,
            id,
            name: v["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("Spotify Connect")
                .into(),
            kind: string(&v["type"]).to_ascii_lowercase(),
            active: v["is_active"] == true,
            volume: v["volume_percent"].as_u64().map(|n| n.min(100) as u8),
        }
    }
    pub fn icon(&self) -> &'static str {
        match self.kind.as_str() {
            "smartphone" | "tablet" => "phone",
            "speaker" | "avr" | "audiodongle" => "speaker",
            _ => "devices",
        }
    }
}
fn outputs(value: &Value) -> Vec<Output> {
    let mut list = items(&value["devices"])
        .map(Output::parse)
        .collect::<Vec<_>>();
    list.sort_by_key(|d| (!d.active, d.restricted));
    list
}

#[derive(Default)]
pub struct Devices {
    pub list: Vec<Output>,
    pub loading: bool,
    pub error: Option<&'static str>,
    pub pending: Option<String>,
    pub remote: Option<Output>,
    pub poll: Option<Instant>,
    pub confirming: bool,
}

pub enum Action {
    Play(Page, Value),
    Resume,
    Pause,
    Next,
    Previous,
    Volume(u8),
    Seek(u64),
    Shuffle(bool),
    Repeat(Repeat),
    Queue(String),
}
pub enum Job {
    List,
    Transfer(String),
    State(String),
    Control(String, Action),
}
pub enum Event {
    List(Result<Vec<Output>, &'static str>),
    Transfer(String, Result<(), &'static str>),
    State(String, Result<Value, &'static str>),
    Control(String, Result<Option<Page>, &'static str>),
}

impl Job {
    fn request(&self, http: &Client) -> RequestBuilder {
        let player = format!("{API}/me/player");
        match self {
            Self::List => http.get(format!("{player}/devices")),
            Self::State(_) => http
                .get(player)
                .query(&[("additional_types", "track,episode")]),
            Self::Transfer(id) => http
                .put(player)
                .json(&json!({"device_ids":[id],"play":false})),
            Self::Control(id, action) => {
                let build = |method, path| {
                    http.request(method, format!("{player}/{path}"))
                        .query(&[("device_id", id)])
                };
                let put = |path| build(Method::PUT, path);
                match action {
                    Action::Play(_, body) => put("play").json(body),
                    Action::Resume => put("play"),
                    Action::Pause => put("pause"),
                    Action::Next => build(Method::POST, "next"),
                    Action::Previous => build(Method::POST, "previous"),
                    Action::Volume(percent) => put("volume").query(&[("volume_percent", percent)]),
                    Action::Seek(ms) => put("seek").query(&[("position_ms", ms)]),
                    Action::Shuffle(on) => put("shuffle").query(&[("state", on)]),
                    Action::Repeat(mode) => put("repeat").query(&[(
                        "state",
                        match mode {
                            Repeat::Off => "off",
                            Repeat::All => "context",
                            Repeat::One => "track",
                        },
                    )]),
                    Action::Queue(uri) => build(Method::POST, "queue").query(&[("uri", uri)]),
                }
            }
        }
    }

    async fn send(&self, http: &Client, access: &str) -> Result<Value, &'static str> {
        let response = self
            .request(http)
            .bearer_auth(access)
            .send()
            .await
            .map_err(|_| "Немає зв’язку зі Spotify Connect")?;
        match response.status().as_u16() {
            204 => Ok(Value::Null),
            200..=299 if matches!(self, Self::List | Self::State(_)) => response
                .json()
                .await
                .map_err(|_| "Не вдалося прочитати відповідь Spotify"),
            200..=299 => Ok(Value::Null),
            401 => Err("Онови доступ до Spotify у налаштуваннях"),
            403 => Err("Spotify заборонив керування. Перевір доступ і Premium"),
            404 => Err("Пристрій недоступний. Онови список"),
            429 => Err("Ліміт запитів Spotify. Повтори пізніше"),
            _ => Err("Не вдалося виконати команду Spotify Connect"),
        }
    }

    pub async fn run(self, http: &Client, access: &str, authorized: bool) -> Event {
        let result = if authorized {
            self.send(http, access).await
        } else {
            Err("Перевір з’єднання та доступ до Spotify")
        };
        match self {
            Self::List => Event::List(result.map(|v| outputs(&v))),
            Self::State(id) => Event::State(id, result),
            Self::Transfer(id) => Event::Transfer(id, result.map(|_| ())),
            Self::Control(id, action) => Event::Control(
                id,
                result.map(|_| match action {
                    Action::Play(page, _) => Some(page),
                    _ => None,
                }),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transfer_uses_one_exact_id_and_keeps_pause() {
        let v = json!({"devices":[{"name":"PC","id":"a"}, {"name":"PC","id":"b","is_active":true},
            {"name":"Private","id":null},{"id":"restricted","is_restricted":true}]});
        let list = outputs(&v);
        assert!(list[0].active && list[2].restricted && list[3].restricted);
        let http = Client::new();
        let request = Job::Transfer(list[1].id.clone())
            .request(&http)
            .build()
            .unwrap();
        assert_eq!(request.method(), Method::PUT);
        assert_eq!(request.url().path(), "/v1/me/player");
        assert_eq!(
            serde_json::from_slice::<Value>(request.body().unwrap().as_bytes().unwrap()).unwrap(),
            json!({"device_ids":["a"],"play":false})
        );
        let next = Job::Control("b".into(), Action::Next)
            .request(&http)
            .build()
            .unwrap();
        assert_eq!(next.url().query(), Some("device_id=b"));
        assert_eq!(next.method(), Method::POST);
    }
}
