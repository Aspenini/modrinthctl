//! End-to-end tests: the real binary against a local mock server. Nothing contacts Modrinth, and
//! the system credential store is disabled.

use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "mrp_super_secret_value";

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Run {
    fn json(&self) -> Value {
        serde_json::from_str(&self.stdout)
            .unwrap_or_else(|e| panic!("{e}\nstdout: {}\nstderr: {}", self.stdout, self.stderr))
    }
}

struct Env {
    server: MockServer,
    dir: tempfile::TempDir,
}

impl Env {
    async fn new() -> Self {
        Env {
            server: MockServer::start().await,
            dir: tempfile::tempdir().unwrap(),
        }
    }

    /// Adds the lookups that most commands need.
    async fn with_basics() -> Self {
        let env = Env::new().await;
        env.get("/v2/project/demo", project()).await;
        env.get("/v2/project/PROJECT1", project()).await;
        env.get("/v2/project/demo/check", json!({"id": "PROJECT1"}))
            .await;
        env.get("/v2/user", json!({"id": "USER1", "username": "dev"}))
            .await;
        env.get(
            "/v2/tag/loader",
            json!([{"icon": "", "name": "fabric", "supported_project_types": ["mod"]},
                   {"icon": "", "name": "minecraft", "supported_project_types": ["resourcepack"]}]),
        )
        .await;
        env.get(
            "/v2/tag/game_version",
            json!([{"version": "1.21.4", "version_type": "release", "date": "2024-12-03T00:00:00Z", "major": false},
                   {"version": "1.21.1", "version_type": "release", "date": "2024-08-08T00:00:00Z", "major": false}]),
        )
        .await;
        env.get(
            "/v2/tag/category",
            json!([{"icon": "", "name": "utility", "project_type": "mod", "header": "categories"}]),
        )
        .await;
        env.get("/v2/version/VERSION1", version("1.0.0")).await;
        env.get("/v2/project/PROJECT1/version", json!([version("1.0.0")]))
            .await;
        env.get("/v2/project/demo/version", json!([version("1.0.0")]))
            .await;
        env.write("dist/demo.zip", "ZIP");
        env
    }

    async fn get(&self, route: &str, body: Value) {
        self.on(
            "GET",
            route,
            ResponseTemplate::new(200).set_body_json(body),
            None,
        )
        .await;
    }

    async fn on(&self, verb: &str, route: &str, response: ResponseTemplate, times: Option<u64>) {
        let mock = Mock::given(method(verb))
            .and(path(route))
            .respond_with(response);
        // Mounted later means checked first, so tests can override the basics.
        let mock = mock.with_priority(if times.is_some() { 1 } else { 5 });
        match times {
            Some(n) => mock.expect(n).mount(&self.server).await,
            None => mock.mount(&self.server).await,
        }
    }

    fn write(&self, name: &str, content: &str) {
        let file = self.dir.path().join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }

    fn run(&self, args: &[&str]) -> Run {
        self.run_with(args, Some(TOKEN), "")
    }

    fn run_with(&self, args: &[&str], token: Option<&str>, stdin: &str) -> Run {
        let mut command = Command::new(env!("CARGO_BIN_EXE_modrinthctl"));
        command
            .args(args)
            .current_dir(self.dir.path())
            .env("MODRINTH_API_URL", format!("{}/v2", self.server.uri()))
            .env("MODRINTHCTL_NO_KEYRING", "1")
            .env("NO_PROXY", "127.0.0.1")
            .env_remove("MODRINTH_TOKEN")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(token) = token {
            command.env("MODRINTH_TOKEN", token);
        }
        let mut child = command.spawn().unwrap();
        // The process may exit without reading its input.
        let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
        let output = child.wait_with_output().unwrap();
        let run = Run {
            code: output.status.code().unwrap(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        };
        // Holds for every command in every test.
        assert!(!run.stdout.contains(TOKEN) && !run.stderr.contains(TOKEN));
        run
    }

    /// Requests that would change something on Modrinth.
    async fn writes(&self) -> Vec<wiremock::Request> {
        let all = self.server.received_requests().await.unwrap();
        all.into_iter()
            .filter(|r| r.method.as_str() != "GET")
            .collect()
    }
}

fn image(n: i64, title: &str) -> Value {
    json!({
        "url": format!("https://cdn.example/{n}_350.webp"),
        "raw_url": format!("https://cdn.example/{n}.webp"),
        "featured": false, "title": title, "description": null,
        "created": "2024-01-01T00:00:00Z", "ordering": n
    })
}

fn project() -> Value {
    json!({
        "id": "PROJECT1", "slug": "demo", "title": "Demo", "description": "Summary",
        "body": "Long text", "project_type": "mod", "status": "approved", "team": "TEAM1",
        "categories": [], "additional_categories": [], "versions": ["VERSION1"],
        "gallery": [image(1, "One"), image(0, "Zero"), image(2, "Two")],
        "client_side": "required", "server_side": "optional", "downloads": 5, "followers": 1,
        "future_field": {"kept": true}
    })
}

fn version(number: &str) -> Value {
    json!({
        "id": "VERSION1", "project_id": "PROJECT1", "name": format!("Demo {number}"),
        "version_number": number, "version_type": "release", "changelog": "Changes",
        "game_versions": ["1.21.1"], "loaders": ["fabric"], "featured": false, "status": "listed",
        "dependencies": [], "date_published": "2024-01-01T00:00:00Z", "downloads": 1, "files": []
    })
}

fn publish<'a>(extra: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec![
        "version",
        "publish",
        "demo",
        "--name",
        "Demo 1.1.0",
        "--version",
        "1.1.0",
        "--file",
        "dist/demo.zip",
        "--game-versions",
        "1.21.1,1.21.4",
        "--loaders",
        "fabric",
        "--json",
    ];
    args.extend(extra);
    args
}

#[tokio::test]
async fn json_output_has_a_stable_envelope_and_keeps_api_fields() {
    let env = Env::with_basics().await;
    let run = env.run(&["project", "get", "demo", "--json"]);
    assert_eq!(run.code, 0);
    let out = run.json();
    assert_eq!(out["schema_version"], 1);
    assert_eq!(out["ok"], true);
    assert_eq!(out["dry_run"], false);
    assert_eq!(out["warnings"], json!([]));
    assert_eq!(out["data"]["id"], "PROJECT1");
    assert_eq!(out["data"]["future_field"]["kept"], true);
}

#[tokio::test]
async fn errors_are_json_on_stdout_and_text_on_stderr() {
    let env = Env::new().await;
    let run = env.run(&["project", "get", "missing", "--json"]);
    assert_eq!(run.code, 6);
    let out = run.json();
    assert_eq!(out["ok"], false);
    assert_eq!(out["error"]["kind"], "not_found");
    assert_eq!(out["error"]["exit_code"], 6);
    assert_eq!(out["error"]["http_status"], 404);
    assert_eq!(out["error"]["api_description"], Value::Null);
    assert!(run.stderr.starts_with("error:"));

    let run = env.run(&["project", "get", "missing"]);
    assert_eq!(run.stdout, "");
}

#[tokio::test]
async fn usage_errors_are_json_too() {
    let env = Env::new().await;
    let run = env.run(&["project", "get", "--json"]);
    assert_eq!(run.code, 2);
    assert_eq!(run.json()["error"]["kind"], "usage");
}

#[tokio::test]
async fn quiet_prints_only_ids() {
    let env = Env::with_basics().await;
    assert_eq!(
        env.run(&["version", "list", "demo", "-q"]).stdout.trim(),
        "VERSION1"
    );
}

#[tokio::test]
async fn unauthorized_errors_tell_bad_tokens_from_missing_scopes() {
    let denied = || {
        ResponseTemplate::new(401).set_body_json(json!({
            "error": "invalid_credentials", "description": "Invalid Authentication Credentials"
        }))
    };
    let args = ["version", "delete", "VERSION1", "--yes", "--json"];

    let env = Env::with_basics().await;
    env.on("DELETE", "/v2/version/VERSION1", denied(), Some(1))
        .await;
    let run = env.run(&args);
    assert_eq!(run.code, 5);
    let error = &run.json()["error"];
    assert_eq!(error["kind"], "permission");
    assert_eq!(error["required_scope"], "VERSION_DELETE");
    assert!(error["hint"].as_str().unwrap().contains("VERSION_DELETE"));

    let env = Env::new().await;
    env.get("/v2/version/VERSION1", version("1")).await;
    env.on("DELETE", "/v2/version/VERSION1", denied(), None)
        .await;
    env.on("GET", "/v2/user", denied(), None).await;
    let run = env.run(&args);
    assert_eq!(run.code, 4);
    assert!(run.stderr.contains("expired"));
}

#[tokio::test]
async fn auth_status_and_login_without_a_token_or_store() {
    let env = Env::with_basics().await;
    let run = env.run(&["auth", "status", "--json"]);
    assert_eq!(run.json()["data"]["user"]["username"], "dev");
    assert_eq!(run.json()["data"]["source"], "environment");

    assert_eq!(env.run_with(&["auth", "status"], None, "").code, 4);
    assert_eq!(env.run_with(&["auth", "login"], None, "").code, 2);
    assert_eq!(
        env.run_with(&["auth", "login", "--with-token"], None, "\n")
            .code,
        3
    );

    // The store is disabled in tests, so saving must fail loudly and never fall back to a file.
    let run = env.run_with(&["auth", "login", "--with-token"], None, TOKEN);
    assert_eq!(run.code, 13);
    assert!(run.stderr.contains("MODRINTH_TOKEN"));
    let run = env.run_with(&["auth", "login", "--with-token", "--dry-run"], None, TOKEN);
    assert_eq!(run.code, 0, "{}", run.stderr);
}

#[tokio::test]
async fn login_rejects_invalid_tokens() {
    let env = Env::new().await;
    env.on("GET", "/v2/user", ResponseTemplate::new(401), Some(1))
        .await;
    let run = env.run_with(&["auth", "login", "--with-token"], None, TOKEN);
    assert_eq!(run.code, 4);
    assert!(run.stderr.contains("not saved"));
}

#[tokio::test]
async fn publish_sends_metadata_and_file_once() {
    let env = Env::with_basics().await;
    env.write("CHANGELOG.md", "# Changes\n- fix");
    env.get("/v2/project/fabric-api/check", json!({"id": "FABRIC01"}))
        .await;
    let created = ResponseTemplate::new(200).set_body_json(version("1.1.0"));
    env.on("POST", "/v2/version", created, Some(1)).await;
    let run = env.run(&publish(&[
        "--changelog-file",
        "CHANGELOG.md",
        "--channel",
        "beta",
        "--featured",
        "--dependency",
        "optional:fabric-api",
    ]));
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.json()["data"]["id"], "VERSION1");
    let writes = env.writes().await;
    let body = String::from_utf8_lossy(&writes[0].body);
    let start = body.find('{').unwrap();
    let data: Value = serde_json::Deserializer::from_str(&body[start..])
        .into_iter()
        .next()
        .unwrap()
        .unwrap();
    assert_eq!(data["project_id"], "PROJECT1");
    assert_eq!(data["name"], "Demo 1.1.0");
    assert_eq!(data["version_number"], "1.1.0");
    assert_eq!(data["version_type"], "beta");
    assert_eq!(data["featured"], true);
    assert_eq!(data["game_versions"], json!(["1.21.1", "1.21.4"]));
    assert_eq!(data["changelog"], "# Changes\n- fix");
    assert_eq!(data["dependencies"][0]["project_id"], "FABRIC01");
    assert_eq!(data["dependencies"][0]["dependency_type"], "optional");
    assert!(body.contains("filename=\"demo.zip\"") && body.contains("ZIP"));
}

#[tokio::test]
async fn publish_reports_all_invalid_metadata_and_sends_nothing() {
    let env = Env::with_basics().await;
    let run = env.run(&[
        "version",
        "publish",
        "demo",
        "--version",
        "1.1.0",
        "--file",
        "nope.zip",
        "--game-versions",
        "9.9.9",
        "--loaders",
        "fabrik",
        "--json",
    ]);
    assert_eq!(run.code, 3);
    let message = run.json()["error"]["message"].to_string();
    for part in ["nope.zip", "9.9.9", "fabrik", "accepted: fabric, minecraft"] {
        assert!(message.contains(part), "{message}");
    }
    assert!(env.writes().await.is_empty());
}

#[tokio::test]
async fn publish_refuses_duplicates_unless_allowed() {
    let env = Env::with_basics().await;
    env.get("/v2/project/PROJECT1/version", json!([])).await;
    let existing = ResponseTemplate::new(200).set_body_json(json!([version("1.1.0")]));
    env.on("GET", "/v2/project/PROJECT1/version", existing, Some(1))
        .await;
    let created = ResponseTemplate::new(200).set_body_json(version("1.1.0"));
    env.on("POST", "/v2/version", created, Some(1)).await;
    let run = env.run(&publish(&[]));
    assert_eq!(run.code, 7);
    assert!(env.writes().await.is_empty());
    assert_eq!(env.run(&publish(&["--allow-duplicate"])).code, 0);
}

#[tokio::test]
async fn publish_allows_the_same_number_for_another_loader() {
    let env = Env::with_basics().await;
    let mut other = version("1.1.0");
    other["loaders"] = json!(["forge"]);
    let existing = ResponseTemplate::new(200).set_body_json(json!([other]));
    env.on("GET", "/v2/project/PROJECT1/version", existing, Some(1))
        .await;
    let created = ResponseTemplate::new(200).set_body_json(version("1.1.0"));
    env.on("POST", "/v2/version", created, Some(1)).await;
    assert_eq!(env.run(&publish(&[])).code, 0);
}

#[tokio::test]
async fn failed_publish_is_not_repeated_and_flags_the_unknown_outcome() {
    let env = Env::with_basics().await;
    env.on("POST", "/v2/version", ResponseTemplate::new(502), Some(1))
        .await;
    let run = env.run(&publish(&[]));
    assert_eq!(run.code, 11);
    assert_eq!(run.json()["error"]["outcome_unknown"], true);
}

#[tokio::test]
async fn dry_run_shows_the_request_and_sends_nothing() {
    let env = Env::with_basics().await;
    let run = env.run(&publish(&["--dry-run"]));
    assert_eq!(run.code, 0, "{}", run.stderr);
    let out = run.json();
    assert_eq!(out["dry_run"], true);
    let request = &out["data"]["requests"][0];
    assert_eq!(request["method"], "POST");
    assert_eq!(request["body"]["version_number"], "1.1.0");
    assert_eq!(request["files"][0]["file_name"], "demo.zip");
    assert_eq!(request["required_scope"], "VERSION_CREATE");
    // Destructive commands need no confirmation in a dry run.
    assert_eq!(env.run(&["project", "delete", "demo", "--dry-run"]).code, 0);
    assert!(env.writes().await.is_empty());
}

#[tokio::test]
async fn dry_run_works_for_invisible_projects_without_a_token() {
    let env = Env::with_basics().await;
    let hidden = ResponseTemplate::new(404);
    env.on("GET", "/v2/project/demo/check", hidden, Some(2))
        .await;
    let run = env.run_with(&publish(&["--dry-run"]), None, "");
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.json()["warnings"].as_array().unwrap().len(), 2);
    assert_eq!(env.run(&publish(&["--dry-run"])).code, 6);
}

#[tokio::test]
async fn config_file_is_used_and_overridden_by_arguments() {
    let env = Env::with_basics().await;
    env.write("sub/dist/a.zip", "A");
    env.write("sub/NOTES.md", "\u{feff}notes");
    env.write(
        "sub/modrinth.toml",
        r#"
        [project]
        slug = "demo"
        [version]
        name = "From file"
        number = "2.0.0"
        channel = "beta"
        game_versions = ["1.21.1"]
        loaders = ["minecraft"]
        files = ["dist/a.zip"]
        changelog_file = "NOTES.md"
        "#,
    );
    let args = [
        "version",
        "publish",
        "--config",
        "sub/modrinth.toml",
        "--dry-run",
        "--json",
    ];
    let run = env.run(&args);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let body = run.json()["data"]["requests"][0]["body"].clone();
    assert_eq!(body["name"], "From file");
    assert_eq!(body["changelog"], "notes");
    assert_eq!(body["loaders"], json!(["minecraft"]));

    let mut args = args.to_vec();
    args.extend([
        "--version",
        "2.0.1",
        "--loaders",
        "fabric",
        "--changelog",
        "- cli",
    ]);
    let body = env.run(&args).json()["data"]["requests"][0]["body"].clone();
    assert_eq!(body["version_number"], "2.0.1");
    assert_eq!(body["name"], "From file");
    assert_eq!(body["version_type"], "beta");
    assert_eq!(body["loaders"], json!(["fabric"]));
    assert_eq!(body["changelog"], "- cli");

    let valid = env.run(&["validate", "--config", "sub/modrinth.toml", "--json"]);
    assert_eq!(valid.json()["data"]["valid"], true, "{}", valid.stderr);
    let shown = env.run(&["config", "show", "--config", "sub/modrinth.toml", "--json"]);
    assert_eq!(shown.json()["data"]["version"]["number"], "2.0.0");
}

#[tokio::test]
async fn init_creates_a_file_that_validate_accepts() {
    let env = Env::with_basics().await;
    let args = ["init", "--project", "demo", "--file", "dist/demo.zip"];
    assert_eq!(env.run(&[&args[..], &["--dry-run"]].concat()).code, 0);
    assert!(!env.dir.path().join("modrinth.toml").exists());
    assert_eq!(env.run(&args).code, 0);
    let run = env.run(&["validate"]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(env.run(&args).code, 7, "must not overwrite");
    assert_eq!(env.run(&["validate", "--config", "missing.toml"]).code, 13);
}

#[tokio::test]
async fn destructive_commands_need_confirmation() {
    let env = Env::with_basics().await;
    env.get("/v2/user/dev", json!({"id": "USER1", "username": "dev"}))
        .await;
    let hash = "a".repeat(40);
    let commands: [&[&str]; 7] = [
        &["project", "delete", "demo"],
        &["project", "edit", "demo", "--remove-icon"],
        &["version", "delete", "VERSION1"],
        &["gallery", "delete", "demo", "--image", "1"],
        &["team", "remove", "demo", "dev"],
        &["team", "transfer", "demo", "dev"],
        &["file", "delete", &hash],
    ];
    for command in commands {
        let run = env.run(&[command, &["--no-interactive"]].concat());
        assert_eq!(run.code, 12, "{command:?}: {}", run.stderr);
    }
    assert!(env.writes().await.is_empty());

    let deleted = ResponseTemplate::new(204);
    env.on("DELETE", "/v2/project/PROJECT1", deleted, Some(1))
        .await;
    assert_eq!(env.run(&["project", "delete", "demo", "-y"]).code, 0);
}

#[tokio::test]
async fn project_edit_sends_only_given_fields() {
    let env = Env::with_basics().await;
    let ok = ResponseTemplate::new(204);
    env.on("PATCH", "/v2/project/PROJECT1", ok, Some(1)).await;
    let run = env.run(&[
        "project",
        "edit",
        "demo",
        "--name",
        "New",
        "--summary",
        "- short",
        "--categories",
        "utility",
        "--clear",
        "wiki-url,donations",
        "--source-url",
        "https://example.com",
    ]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let body: Value = serde_json::from_slice(&env.writes().await[0].body).unwrap();
    assert_eq!(
        body,
        json!({
            "title": "New", "description": "- short", "categories": ["utility"],
            "wiki_url": null, "donation_urls": [], "source_url": "https://example.com"
        })
    );
    assert_eq!(env.run(&["project", "edit", "demo"]).code, 2);
    assert_eq!(
        env.run(&["project", "edit", "demo", "--categories", "nope"])
            .code,
        3
    );
    assert_eq!(
        env.run(&["project", "edit", "demo", "--slug", "a b"]).code,
        3
    );
}

#[tokio::test]
async fn project_create_builds_a_draft_with_icon() {
    let env = Env::with_basics().await;
    env.write("icon.png", "PNG");
    env.get("/v2/tag/license/MIT", json!({"title": "MIT", "body": ""}))
        .await;
    let bad = ResponseTemplate::new(400);
    env.on("GET", "/v2/tag/license/NOPE", bad, Some(1)).await;
    env.on(
        "POST",
        "/v2/project",
        ResponseTemplate::new(200).set_body_json(project()),
        Some(1),
    )
    .await;
    let create = |slug, license| {
        env.run(&[
            "project",
            "create",
            "--slug",
            slug,
            "--name",
            "Demo",
            "--summary",
            "S",
            "--license",
            license,
            "--client-side",
            "required",
            "--server-side",
            "optional",
            "--icon",
            "icon.png",
            "--json",
        ])
    };
    assert_eq!(create("new-demo", "NOPE").code, 3);
    assert_eq!(create("demo", "MIT").code, 7, "slug is taken");
    let run = create("new-demo", "MIT");
    assert_eq!(run.code, 0, "{}", run.stderr);
    let body = String::from_utf8_lossy(&env.writes().await[0].body).into_owned();
    assert!(body.contains("name=\"icon\"; filename=\"icon.png\""));
    assert!(body.contains(r#""is_draft":true"#));
}

#[tokio::test]
async fn search_collects_pages_and_builds_facets() {
    let env = Env::new().await;
    let hit = |i: u64| {
        json!({"project_id": format!("P{i}"), "slug": null, "title": "T", "description": "",
               "project_type": "mod"})
    };
    let facets = json!([
        ["project_type:mod", "project_type:shader"],
        ["categories:fabric"],
        ["categories:utility"],
        ["categories:magic"],
        ["downloads>=5"]
    ]);
    for (offset, count) in [(0, 100), (100, 50)] {
        let hits: Vec<_> = (offset..offset + count).map(hit).collect();
        Mock::given(path("/v2/search"))
            .and(query_param("offset", offset.to_string()))
            .and(query_param("limit", count.to_string()))
            .and(query_param("facets", facets.to_string()))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"hits": hits, "offset": offset, "limit": count, "total_hits": 900}),
            ))
            .expect(1)
            .mount(&env.server)
            .await;
    }
    let run = env.run(&[
        "project",
        "search",
        "x",
        "--type",
        "mod,shader",
        "--loaders",
        "fabric",
        "--categories",
        "utility,magic",
        "--facets",
        r#"[["downloads>=5"]]"#,
        "--limit",
        "150",
        "--json",
    ]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let data = &run.json()["data"];
    assert_eq!(data["items"].as_array().unwrap().len(), 150);
    assert_eq!(data["total"], 900);
}

#[tokio::test]
async fn gallery_list_is_sorted_and_reorder_changes_only_moved_images() {
    let env = Env::with_basics().await;
    let run = env.run(&["gallery", "list", "demo", "--json"]);
    let titles: Vec<_> = run.json()["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(titles, ["Zero", "One", "Two"]);

    // New order: One, Zero, Two. "Two" keeps its position, so it needs no request.
    let ok = ResponseTemplate::new(204);
    env.on("PATCH", "/v2/project/PROJECT1/gallery", ok, Some(2))
        .await;
    assert_eq!(
        env.run(&["gallery", "reorder", "demo", "--order", "2"])
            .code,
        0
    );
    let writes = env.writes().await;
    let pairs = |i: usize| writes[i].url.query_pairs().into_owned().collect::<Vec<_>>();
    assert!(pairs(0).contains(&("url".into(), "https://cdn.example/1_350.webp".into())));
    assert!(pairs(0).contains(&("ordering".into(), "0".into())));
    assert!(pairs(1).contains(&("url".into(), "https://cdn.example/0_350.webp".into())));

    assert_eq!(
        env.run(&["gallery", "reorder", "demo", "--order", "1,1"])
            .code,
        3
    );
    assert_eq!(
        env.run(&["gallery", "reorder", "demo", "--order", "9"])
            .code,
        6
    );
}

#[tokio::test]
async fn gallery_upload_sends_each_file_after_the_existing_images() {
    let env = Env::with_basics().await;
    env.write("a.png", "A");
    env.write("b.webp", "B");
    env.write("c.txt", "C");
    let ok = ResponseTemplate::new(204);
    env.on("POST", "/v2/project/PROJECT1/gallery", ok, Some(2))
        .await;
    let run = env.run(&[
        "gallery",
        "upload",
        "demo",
        "a.png",
        "b.webp",
        "--title",
        "First",
        "--featured",
    ]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let writes = env.writes().await;
    let query = |i: usize| writes[i].url.query().unwrap().to_owned();
    assert_eq!(query(0), "ext=png&featured=true&title=First&ordering=3");
    assert_eq!(query(1), "ext=webp&featured=false&ordering=4");
    assert_eq!(writes[0].headers["content-type"], "image/png");
    assert_eq!(writes[0].body, b"A");
    // A bad file stops the command before anything is uploaded.
    assert_eq!(
        env.run(&["gallery", "upload", "demo", "a.png", "c.txt"])
            .code,
        3
    );
}

#[tokio::test]
async fn gallery_edit_and_delete_accept_raw_urls() {
    let env = Env::with_basics().await;
    let route = "/v2/project/PROJECT1/gallery";
    env.on("PATCH", route, ResponseTemplate::new(204), Some(1))
        .await;
    env.on("DELETE", route, ResponseTemplate::new(204), Some(1))
        .await;
    let raw = "https://cdn.example/2.webp";
    let run = env.run(&["gallery", "edit", "demo", "--image", raw, "--title", "New"]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let run = env.run(&["gallery", "delete", "demo", "--image", raw, "--yes"]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    for write in env.writes().await {
        let url = write
            .url
            .query_pairs()
            .find(|(k, _)| k == "url")
            .unwrap()
            .1
            .into_owned();
        assert_eq!(url, "https://cdn.example/2_350.webp");
    }
}

fn with_file(env: &Env, name: &str, sha512: &str) -> Value {
    let mut version = version("1.0.0");
    version["files"] = json!([{
        "hashes": {"sha1": "b".repeat(40), "sha512": sha512},
        "url": format!("{}/cdn/demo.zip", env.server.uri()),
        "filename": name, "primary": true, "size": 3, "file_type": null
    }]);
    version
}

fn files_in(dir: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(dir).unwrap();
    entries
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect()
}

#[tokio::test]
async fn download_verifies_hashes_and_keeps_existing_files() {
    let env = Env::new().await;
    let hash = "8a2ed3e8d6d3ab4dc4e4cbb8c1c8c1d3"; // Wrong on purpose.
    env.get("/v2/version/BAD", with_file(&env, "demo.zip", hash))
        .await;
    env.get("/v2/version/EVIL", with_file(&env, "../evil.zip", hash))
        .await;
    let file = ResponseTemplate::new(200).set_body_string("ZIP");
    env.on("GET", "/cdn/demo.zip", file, None).await;
    let run = env.run(&["version", "download", "BAD", "-o", "out"]);
    assert_eq!(run.code, 3, "{}", run.stderr);
    assert!(files_in(&env.dir.path().join("out")).is_empty());
    assert_eq!(env.run(&["version", "download", "EVIL"]).code, 3);

    let good = modrinthctl_api::sha512_hex(b"ZIP");
    env.get("/v2/version/GOOD", with_file(&env, "demo.zip", &good))
        .await;
    let args = ["version", "download", "GOOD", "-o", "out"];
    assert_eq!(env.run(&args).code, 0);
    assert_eq!(files_in(&env.dir.path().join("out")), ["demo.zip"]);
    assert_eq!(env.run(&args).code, 7);
    assert_eq!(env.run(&[&args[..], &["--force"]].concat()).code, 0);
}

#[tokio::test]
async fn version_edit_reports_an_ignored_primary_file() {
    let env = Env::new().await;
    let mut before = with_file(&env, "a.jar", &"1".repeat(128));
    let mut second = before["files"][0].clone();
    second["filename"] = json!("b.jar");
    second["primary"] = json!(false);
    second["hashes"]["sha512"] = json!("2".repeat(128));
    before["files"].as_array_mut().unwrap().push(second);
    env.get("/v2/version/VERSION1", before).await;
    let ok = ResponseTemplate::new(204);
    env.on("PATCH", "/v2/version/VERSION1", ok, Some(1)).await;
    let run = env.run(&["version", "edit", "VERSION1", "--primary-file", "b.jar"]);
    assert_eq!(run.code, 10);
    assert!(run.stderr.contains("did not change the primary file"));
    let body: Value = serde_json::from_slice(&env.writes().await[0].body).unwrap();
    assert_eq!(body, json!({"primary_file": ["sha512", "2".repeat(128)]}));
}

#[tokio::test]
async fn version_edit_and_lookup_by_number() {
    let env = Env::with_basics().await;
    env.get("/v2/project/demo/version/1.0.0", version("1.0.0"))
        .await;
    let ok = ResponseTemplate::new(204);
    env.on("PATCH", "/v2/version/VERSION1", ok, Some(1)).await;
    let run = env.run(&[
        "version",
        "edit",
        "1.0.0",
        "--project",
        "demo",
        "--featured=false",
        "--status",
        "archived",
        "--changelog",
        "- x",
        "--clear-dependencies",
    ]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let body: Value = serde_json::from_slice(&env.writes().await[0].body).unwrap();
    assert_eq!(
        body,
        json!({"featured": false, "status": "archived", "changelog": "- x", "dependencies": []})
    );
}

#[tokio::test]
async fn team_commands_resolve_ids() {
    let env = Env::with_basics().await;
    env.get(
        "/v2/user/friend",
        json!({"id": "FRIEND01", "username": "friend"}),
    )
    .await;
    let ok = || ResponseTemplate::new(204);
    env.on("POST", "/v2/team/TEAM1/members", ok(), Some(1))
        .await;
    env.on("PATCH", "/v2/team/TEAM1/members/FRIEND01", ok(), Some(1))
        .await;
    assert_eq!(env.run(&["team", "add", "demo", "friend"]).code, 0);
    let run = env.run(&[
        "team",
        "edit",
        "demo",
        "friend",
        "--permissions",
        "upload_version,edit_body",
        "--role",
        "Artist",
    ]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let writes = env.writes().await;
    assert_eq!(writes[0].body, br#"{"user_id":"FRIEND01"}"#);
    let body: Value = serde_json::from_slice(&writes[1].body).unwrap();
    assert_eq!(body, json!({"role": "Artist", "permissions": 9}));
}

#[tokio::test]
async fn file_lookup_hashes_local_files() {
    let env = Env::with_basics().await;
    let hash = modrinthctl_api::sha512_hex(b"ZIP");
    let found = json!({hash.clone(): version("1.0.0")});
    let response = ResponseTemplate::new(200).set_body_json(found);
    env.on("POST", "/v2/version_files", response, Some(2)).await;
    let missing = "c".repeat(40);
    // Lookups are POST requests but change nothing, so they work without a token.
    let run = env.run_with(
        &["file", "lookup", "dist/demo.zip", &missing, "--json"],
        None,
        "",
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    let items = run.json()["data"]["items"].clone();
    assert_eq!(items[0]["version"]["id"], "VERSION1");
    assert_eq!(items[0]["hash"], hash.as_str());
    assert_eq!(items[1]["version"], Value::Null);
}

#[tokio::test]
async fn verbose_logs_requests_to_stderr_only() {
    let env = Env::with_basics().await;
    let run = env.run(&["project", "get", "demo", "--json", "--verbose"]);
    run.json();
    assert!(run.stderr.contains("> GET ") && run.stderr.contains("< HTTP 200"));
}

#[tokio::test]
async fn completions_exist_for_all_shells() {
    let env = Env::new().await;
    for shell in ["bash", "zsh", "fish", "powershell"] {
        let run = env.run(&["completions", shell]);
        assert_eq!(run.code, 0);
        assert!(run.stdout.contains("modrinthctl"), "{shell}");
    }
}
