use std::collections::HashSet;

use super::Fixture;

const HEADER: &str = "X-Request-Id";

#[tokio::test]
async fn every_response_has_a_new_id() {
    let server = Fixture::new().serve().await;
    let mut seen = HashSet::new();
    for path in ["/health", "/ready", "/unknown", "/health"] {
        let reply = server.get(path).await;
        let id = reply.request_id();
        let uuid = id.strip_prefix("req_").unwrap();
        let groups: Vec<_> = uuid.split('-').map(str::len).collect();
        assert_eq!(groups, [8, 4, 4, 4, 12], "{id}");
        assert!(uuid.bytes().all(|c| c == b'-' || c.is_ascii_hexdigit()));
        assert!(seen.insert(id.to_owned()), "{id} was used twice");
    }
}

#[tokio::test]
async fn an_acceptable_id_of_the_client_is_used() {
    let server = Fixture::new().serve().await;
    let longest = "x".repeat(64);
    for id in ["a", "Az09_-", longest.as_str()] {
        for path in ["GET /health", "GET /unknown"] {
            let reply = server.send(path, &[(HEADER, id)], "").await;
            assert_eq!(reply.request_id(), id);
        }
        let reply = server.send("GET /unknown", &[(HEADER, id)], "").await;
        assert_eq!(reply.json()["request_id"], id);
    }
}

#[tokio::test]
async fn any_other_id_is_replaced() {
    let server = Fixture::new().serve().await;
    let too_long = "x".repeat(65);
    let wrong = [
        "",
        too_long.as_str(),
        "a b",
        "a.b",
        "a/b",
        "a,b",
        "a\"b",
        "é",
    ];
    let mut cases: Vec<_> = wrong.iter().map(|id| vec![(HEADER, *id)]).collect();
    cases.push(vec![(HEADER, "first"), (HEADER, "second")]);
    cases.push(vec![(HEADER, "same"), (HEADER, "same")]);
    for headers in cases {
        let reply = server.send("GET /unknown", &headers, "").await;
        let id = reply.request_id();
        assert!(
            id.starts_with("req_") && id.len() == 40,
            "{headers:?}: {id}"
        );
        assert_eq!(reply.json()["request_id"], id);
    }
}
