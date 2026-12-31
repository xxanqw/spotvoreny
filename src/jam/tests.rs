use super::*;
use serde_json::json;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

#[test]
fn distinguishes_background_speakers_and_guests_from_active_hosts() {
    assert!(parse(&json!({"active":false})).unwrap().is_none());
    let mut body = json!({
        "session_id":"session-1","initial_session_type":"IN_PERSON",
        "is_session_owner":true, "session_owner_id":"host",
        "join_session_uri":"spotify:socialsession:Test_123",
        "session_members":[{"id":"host","display_name":"One"}]
    });
    assert!(parse(&body).unwrap().is_none());
    body["active"] = json!(true);
    let jam = parse(&body).unwrap().unwrap();
    assert!(jam.owner && jam.members[0].host);
    assert_eq!(jam.members[0].name, "One");
    assert_eq!(
        jam.invite.as_deref(),
        Some("https://open.spotify.com/socialsession/Test_123")
    );
    body["is_session_owner"] = json!(false);
    assert!(parse(&body).unwrap().unwrap().invite.is_none());
    body["active"] = json!(false);
    body["initial_session_type"] = json!("REMOTE");
    assert!(parse(&body).unwrap().is_none());
}

#[test]
fn never_shares_a_device_session_id_or_foreign_link() {
    let mut body = json!({"sessionId":"only-id","isSessionOwner":true, "initialSessionType":4});
    for url in [
        "https://example.com/socialsession/abc",
        "https://open.spotify.com/socialsession/../playlist",
        "https://open.spotify.com/socialsession/abc#fragment",
        "https://open.spotify.com/socialsession/abc%20xyz",
    ] {
        body["joinSessionUrl"] = json!(url);
        assert!(parse(&body).unwrap().unwrap().invite.is_none());
    }
    body["joinSessionUrl"] = json!("hm://social-connect/v2/sessions/join/ABC");
    assert_eq!(invitation(&body), Some(format!("{LINK}ABC")));
    body["joinSessionUrl"] = json!("https://open.spotify.com/socialsession/ABC?si=discard");
    assert_eq!(invitation(&body), Some(format!("{LINK}ABC")));
    body["joinSessionToken"] = json!("different");
    assert!(invitation(&body).is_none());
    assert!(matches!(
        parse(&json!({"session_id":"x"})),
        Err(Failure::Unconfirmed)
    ));
    assert!(matches!(
        parse(&json!({"active":true})),
        Err(Failure::Invalid)
    ));
    let client = Client::new();
    for invalid in ["", "../", "x?y", "x/y", "x&y=1"] {
        assert!(
            Action::End(invalid.into())
                .request(&client, "http://localhost")
                .is_err()
        );
        assert!(
            Action::Start(invalid.into())
                .request(&client, "http://localhost")
                .is_err()
        );
    }
}

const CURRENT: &str = "GET /social-connect/v2/sessions/current HTTP/1.1";
const START: &str = "GET /social-connect/v2/sessions/current_or_new?activate=true&local_device_id=pc-1&type=REMOTE HTTP/1.1";
const END: &str = "DELETE /social-connect/v3/sessions/s1 HTTP/1.1";
const HOST: &str = r#"{"session":{"sessionId":"s1","isSessionOwner":true,"hostActiveDeviceId":"pc-1","active":true,"joinSessionToken":"Synthetic","sessionOwnerId":"one","sessionMembers":[{"id":"one","displayName":"Host"},{"id":"two","username":"Guest"}]}}"#;

// Exercise the actual reqwest methods, URL encoding, status handling and
// read-after-write sequence without starting librespot or contacting Spotify.
async fn mock(action: Action, sequence: Vec<(&'static str, u16, &'static str)>) -> Outcome {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        for (line, status, body) in sequence {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut bytes = Vec::new();
            while !bytes.ends_with(b"\r\n\r\n") {
                assert!(socket.read_buf(&mut bytes).await.unwrap() > 0);
            }
            assert_eq!(
                std::str::from_utf8(&bytes).unwrap().lines().next(),
                Some(line)
            );
            let reply = format!(
                "HTTP/1.1 {status} mock\r\nConnection: close\r\nContent-Type: application/json\r\nRetry-After: 75\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(reply.as_bytes()).await.unwrap();
        }
    });
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap();
    let result = perform(action, |a| a.request(&client, &base)).await;
    tokio::time::timeout(Duration::from_secs(2), server)
        .await
        .unwrap()
        .unwrap();
    result
}

#[tokio::test]
async fn host_round_trip_reads_back_members_and_end() {
    let start = mock(
        Action::Start("pc-1".into()),
        vec![(START, 200, r#"{"session_id":"s1"}"#), (CURRENT, 200, HOST)],
    )
    .await;
    let jam = start.unwrap().unwrap();
    assert_eq!(jam.members.len(), 2);
    assert!(jam.owner && jam.members[0].host && !jam.members[1].host);
    assert_eq!(jam.members[1].name, "Guest");
    assert_eq!(jam.invite, Some(format!("{LINK}Synthetic")));
    let end = mock(
        Action::End(jam.id),
        vec![(END, 200, ""), (CURRENT, 404, "")],
    )
    .await;
    assert!(end.unwrap().is_none());
}

#[tokio::test]
async fn no_success_on_unconfirmed_changes_or_error_responses() {
    for (status, failure) in [
        (401, Failure::SignIn),
        (403, Failure::Denied),
        (429, Failure::Limited(75)),
        (500, Failure::Unconfirmed),
        (200, Failure::Invalid),
    ] {
        let reply = mock(Action::Start("pc-1".into()), vec![(START, status, "bad")]).await;
        assert_eq!(reply.err(), Some(failure));
    }
    for (reply, error) in [
        (
            r#"{"session_id":"s2","active":true,"is_session_owner":true}"#,
            Failure::Unconfirmed,
        ),
        (
            r#"{"session_id":"s1","active":true,"is_session_owner":false}"#,
            Failure::Unconfirmed,
        ),
        (
            r#"{"session_id":"s1","active":false,"is_session_owner":true}"#,
            Failure::Unconfirmed,
        ),
        (
            r#"{"session_id":"s1","active":true,"is_session_owner":true,"hostActiveDeviceId":"other"}"#,
            Failure::Changed,
        ),
    ] {
        let result = mock(
            Action::Start("pc-1".into()),
            vec![(START, 200, HOST), (CURRENT, 200, reply)],
        )
        .await;
        assert_eq!(result.err(), Some(error));
    }
    let end = mock(
        Action::End("s1".into()),
        vec![(END, 204, ""), (CURRENT, 200, HOST)],
    )
    .await;
    assert_eq!(end.err(), Some(Failure::Unconfirmed));
}
