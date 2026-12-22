//! Tests of the client against a local mock server. Nothing here contacts Modrinth.

use modrinthctl_api::*;
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wiremock::matchers::{body_json, body_string_contains, header, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const TOKEN: &str = "mrp_test_token";

fn builder(server: &MockServer) -> ClientBuilder {
    Client::builder("modrinthctl-tests/0.1.0")
        .base_url(format!("{}/v2", server.uri()))
        .token(Token::new(TOKEN))
        .retry_delay(Duration::from_millis(5))
}

fn client(server: &MockServer) -> Client {
    builder(server).build().unwrap()
}

fn version_json() -> serde_json::Value {
    json!({
        "id": "VERSION1", "project_id": "PROJECT1", "name": "One", "version_number": "1.0.0",
        "version_type": "release", "game_versions": ["1.21.1"], "loaders": ["fabric"],
        "files": [], "new_api_field": 7
    })
}

async fn respond(server: &MockServer, verb: &str, route: &str, response: ResponseTemplate, n: u64) {
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(response)
        .expect(n)
        .mount(server)
        .await;
}

#[tokio::test]
async fn sends_token_and_user_agent_and_keeps_unknown_fields() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v2/version/VERSION1"))
        .and(header("authorization", TOKEN))
        .and(header("user-agent", "modrinthctl-tests/0.1.0"))
        .respond_with(ResponseTemplate::new(200).set_body_json(version_json()))
        .expect(1)
        .mount(&server)
        .await;
    let version = client(&server).get_version("VERSION1").await.unwrap();
    assert_eq!(version.extra["new_api_field"], 7);
}

#[tokio::test]
async fn reads_are_retried_after_server_errors() {
    let server = MockServer::start().await;
    Mock::given(path("/v2/version/VERSION1"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(2)
        .expect(2)
        .mount(&server)
        .await;
    respond(
        &server,
        "GET",
        "/v2/version/VERSION1",
        ResponseTemplate::new(200).set_body_json(version_json()),
        1,
    )
    .await;
    client(&server).get_version("VERSION1").await.unwrap();
}

#[tokio::test]
async fn retries_are_bounded() {
    let server = MockServer::start().await;
    respond(
        &server,
        "GET",
        "/v2/version/V",
        ResponseTemplate::new(502),
        3,
    )
    .await;
    let client = builder(&server).max_retries(2).build().unwrap();
    let error = client.get_version("V").await.unwrap_err();
    assert_eq!(error.status(), Some(502));
    assert!(!error.outcome_unknown());
}

#[tokio::test]
async fn publishing_is_never_retried_after_a_server_error() {
    let server = MockServer::start().await;
    for status in [500, 502, 504] {
        server.reset().await;
        respond(
            &server,
            "POST",
            "/v2/version",
            ResponseTemplate::new(status),
            1,
        )
        .await;
        let error = client(&server)
            .create_version(&VersionCreate::default(), vec![], 0)
            .await
            .unwrap_err();
        assert_eq!(error.status(), Some(status));
        assert!(error.outcome_unknown());
        server.verify().await;
    }
}

#[tokio::test]
async fn publishing_is_never_retried_after_a_timeout() {
    let server = MockServer::start().await;
    let slow = ResponseTemplate::new(200)
        .set_body_json(version_json())
        .set_delay(Duration::from_secs(5));
    respond(&server, "POST", "/v2/version", slow, 1).await;
    let client = builder(&server)
        .transfer_timeout(Duration::from_millis(300))
        .build()
        .unwrap();
    let error = client
        .create_version(&VersionCreate::default(), vec![], 0)
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Network { timeout: true, .. }));
    assert!(error.outcome_unknown());
}

#[tokio::test]
async fn rate_limited_writes_are_retried_because_they_were_not_processed() {
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(429).insert_header("X-Ratelimit-Reset", "1"))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    respond(
        &server,
        "DELETE",
        "/v2/version/V",
        ResponseTemplate::new(204),
        1,
    )
    .await;
    let events = Arc::new(Mutex::new(Vec::new()));
    let seen = events.clone();
    let client = builder(&server)
        .observer(move |e| seen.lock().unwrap().push(format!("{e:?}")))
        .build()
        .unwrap();
    client.delete_version("V").await.unwrap();
    let events = events.lock().unwrap().join("\n");
    assert!(events.contains("wait: 1s"), "{events}");
    assert!(!events.contains(TOKEN));
}

#[tokio::test]
async fn long_rate_limits_are_reported_instead_of_waited_for() {
    let server = MockServer::start().await;
    let limited = ResponseTemplate::new(429).insert_header("Retry-After", "3600");
    respond(&server, "GET", "/v2/version/V", limited, 1).await;
    match client(&server).get_version("V").await.unwrap_err() {
        Error::Api(e) => assert_eq!(e.retry_after, Some(3600)),
        other => panic!("{other}"),
    }
}

#[tokio::test]
async fn refused_connections_have_a_known_outcome() {
    // Port 1 is reserved and closed, so nothing can have received the request.
    let client = Client::builder("t")
        .base_url("http://127.0.0.1:1/v2")
        .token(Token::new(TOKEN))
        .max_retries(0)
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let error = client.delete_version("V").await.unwrap_err();
    assert!(matches!(error, Error::Network { .. }));
    assert!(!error.outcome_unknown());
}

#[tokio::test]
async fn api_error_details_are_preserved() {
    let server = MockServer::start().await;
    let body = json!({"error": "invalid_input", "description": "bad loader", "details": ["x"]});
    let response = ResponseTemplate::new(400).set_body_json(body);
    respond(&server, "PATCH", "/v2/project/p", response, 1).await;
    let error = client(&server)
        .edit_project("p", &ProjectEdit::default())
        .await
        .unwrap_err();
    let text = error.to_string();
    for part in ["400", "invalid_input", "bad loader", "[\"x\"]"] {
        assert!(text.contains(part), "{text}");
    }
    match error {
        Error::Api(e) => assert_eq!(e.required_scope, Some("PROJECT_WRITE")),
        other => panic!("{other}"),
    }
}

#[tokio::test]
async fn html_error_pages_are_not_shown() {
    let server = MockServer::start().await;
    let page = ResponseTemplate::new(403).set_body_string("<html>blocked</html>");
    respond(&server, "GET", "/v2/version/V", page, 1).await;
    let error = client(&server).get_version("V").await.unwrap_err();
    assert!(!error.to_string().contains("html"));
}

#[tokio::test]
async fn writes_need_a_token_and_are_not_sent_without_one() {
    let server = MockServer::start().await;
    let client = builder(&server).token(None).build().unwrap();
    let error = client.delete_project("p").await.unwrap_err();
    assert!(matches!(
        error,
        Error::MissingToken {
            required_scope: Some("PROJECT_DELETE")
        }
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn renamed_projects_are_followed_with_method_and_body() {
    let server = MockServer::start().await;
    let moved = ResponseTemplate::new(308).insert_header("Location", "/v2/project/NEWID");
    respond(&server, "PATCH", "/v2/project/old", moved, 1).await;
    Mock::given(method("PATCH"))
        .and(path("/v2/project/NEWID"))
        .and(header("authorization", TOKEN))
        .and(body_json(json!({"title": "T", "wiki_url": null})))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let edit = ProjectEdit {
        title: Some("T".into()),
        wiki_url: Some(None),
        ..Default::default()
    };
    client(&server).edit_project("old", &edit).await.unwrap();
}

#[tokio::test]
async fn unsafe_redirects_are_not_followed() {
    let other = MockServer::start().await;
    let server = MockServer::start().await;
    // A 302 would silently turn the write into a GET; another host must never see the token.
    let found = ResponseTemplate::new(302).insert_header("Location", "/v2/ok");
    respond(&server, "DELETE", "/v2/version/A", found, 1).await;
    let elsewhere = ResponseTemplate::new(308).insert_header("Location", other.uri().as_str());
    respond(&server, "DELETE", "/v2/version/B", elsewhere, 1).await;
    let client = client(&server);
    assert_eq!(
        client.delete_version("A").await.unwrap_err().status(),
        Some(302)
    );
    assert_eq!(
        client.delete_version("B").await.unwrap_err().status(),
        Some(308)
    );
    assert!(other.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn version_upload_has_the_documented_multipart_layout() {
    let server = MockServer::start().await;
    let created = ResponseTemplate::new(200).set_body_json(version_json());
    respond(&server, "POST", "/v2/version", created, 1).await;
    let file = |name: &str, content: &str| FilePart {
        file_name: name.into(),
        bytes: content.into(),
    };
    let files = vec![
        (file("mod.jar", "MAIN-CONTENT"), None),
        (file("src.jar", "SOURCES"), Some("sources-jar".into())),
    ];
    client(&server)
        .create_version(&VersionCreate::default(), files, 0)
        .await
        .unwrap();
    let requests: Vec<Request> = server.received_requests().await.unwrap();
    let body = String::from_utf8(requests[0].body.clone()).unwrap();
    let data_at = body.find("name=\"data\"").unwrap();
    let file_at = body.find("name=\"file-0\"; filename=\"mod.jar\"").unwrap();
    assert!(data_at < file_at, "data must come first");
    assert!(body.contains("MAIN-CONTENT") && body.contains("SOURCES"));
    assert!(body.contains(r#""file_parts":["file-0","file-1"]"#));
    assert!(body.contains(r#""primary_file":"file-0""#));
    assert!(body.contains(r#""file_types":{"file-1":"sources-jar"}"#));
}

#[tokio::test]
async fn project_creation_is_always_a_draft() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v2/project"))
        .and(body_string_contains(r#""is_draft":true"#))
        .and(body_string_contains(r#""initial_versions":[]"#))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "P", "slug": "s", "title": "T", "description": "", "project_type": "mod",
            "status": "draft", "team": "TEAM"
        })))
        .expect(1)
        .mount(&server)
        .await;
    let project = client(&server)
        .create_project(&ProjectCreate::default(), None)
        .await
        .unwrap();
    assert_eq!(project.status, "draft");
}

#[tokio::test]
async fn dry_run_records_writes_but_sends_only_reads() {
    let server = MockServer::start().await;
    let found = ResponseTemplate::new(200).set_body_json(json!({"id": "P"}));
    respond(&server, "GET", "/v2/project/p/check", found, 1).await;
    let client = builder(&server).token(None).dry_run(true).build().unwrap();
    client.project_id("p").await.unwrap();
    client.delete_project("P").await.unwrap();
    let image = GalleryUpload {
        extension: "png".into(),
        bytes: vec![1, 2, 3],
        featured: false,
        title: None,
        description: None,
        ordering: None,
    };
    client.add_gallery_image("P", image).await.unwrap();
    let version = VersionCreate::default();
    let create = client.create_version(&version, vec![], 0).await;
    assert!(matches!(create, Err(Error::DryRun)));
    let planned = client.planned_requests();
    assert_eq!(planned.len(), 3);
    assert_eq!(planned[0].method, "DELETE");
    assert_eq!(planned[0].path, "/v2/project/P");
    assert_eq!(planned[1].files[0]["size"], 3);
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn query_values_are_encoded() {
    let server = MockServer::start().await;
    let image = "https://cdn.modrinth.com/a b.png?x=1&y=2";
    Mock::given(method("DELETE"))
        .and(path("/v2/project/p/gallery"))
        .and(query_param("url", image))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    client(&server)
        .delete_gallery_image("p", image)
        .await
        .unwrap();
}

#[tokio::test]
async fn downloads_do_not_send_the_token() {
    let server = MockServer::start().await;
    let file = ResponseTemplate::new(200).set_body_string("content");
    respond(&server, "GET", "/file.jar", file, 1).await;
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("file.jar");
    let url = format!("{}/file.jar", server.uri());
    let download = client(&server).download(&url, &target).await.unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"content");
    assert_eq!(download.size, 7);
    assert_eq!(download.sha512, sha512_hex(b"content"));
    let requests = server.received_requests().await.unwrap();
    assert!(!requests[0].headers.contains_key("authorization"));
}

#[tokio::test]
async fn malformed_responses_are_decode_errors() {
    let server = MockServer::start().await;
    let response = ResponseTemplate::new(200).set_body_string("not json");
    respond(&server, "GET", "/v2/version/V", response, 1).await;
    let error = client(&server).get_version("V").await.unwrap_err();
    assert!(matches!(error, Error::Decode { .. }));
}
