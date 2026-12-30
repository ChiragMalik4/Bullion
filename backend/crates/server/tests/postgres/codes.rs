//! Codes with the real program. Those that read an email need the development adapter; run them
//! with `npm run db:test:email`.

use serde_json::json;
use sqlx::PgPool;

use super::auth::{assert_code, post, registration, status, with_token};
use super::{Db, body};

const RESEND: &str = "POST /api/v1/auth/verify-email/resend";
const FORGOT: &str = "/api/v1/auth/password/forgot";
const RESET: &str = "/api/v1/auth/password/reset";

/// As in production until a real adapter is chosen: nothing pretends to have been sent.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn without_a_sender_no_code_is_made(pool: PgPool) {
    let db = Db::new(pool);
    let server = db.start(&[]);
    let address = server.address();
    let reply = post(
        address,
        "/api/v1/auth/register",
        &registration("asha@example.com"),
    );
    assert_eq!(status(&reply), 201, "{reply}");
    let token = body(&reply)["tokens"]["access_token"].clone();
    let mut replies = vec![with_token(address, RESEND, token.as_str().unwrap())];
    for email in ["asha@example.com", "nobody@example.com"] {
        replies.push(post(address, FORGOT, &json!({ "email": email })));
    }
    for reply in replies {
        assert_code(&reply, 503, "EMAIL_UNAVAILABLE");
        assert!(!reply.to_lowercase().contains("retry-after"), "{reply}");
    }
    let request = json!({
        "email": "asha@example.com", "code": "123456", "new_password": "another long secret",
    });
    let reply = post(address, RESET, &request);
    assert_code(&reply, 422, "CODE_INVALID_OR_EXPIRED");
    let codes = "SELECT id::text FROM email_codes UNION SELECT id::text FROM wrong_email_codes";
    assert!(db.column(codes).await.is_empty());
    server.kill();
    db.unused().await;
}

#[cfg(feature = "dev-email")]
mod with_emails {
    use std::fs;
    use std::net::SocketAddr;
    use std::path::PathBuf;
    use std::time::Duration;

    use serde_json::Value;

    use super::*;
    use crate::auth::PASSWORD;

    const NEW: &str = "kept-secret and longer";
    const DEV: [(&str, &str); 3] = [
        ("EMAIL_SENDER", "dev-file"),
        ("LOG_LEVEL", "trace"),
        ("LOG_FORMAT", "json"),
    ];

    /// The emails to one address that nobody else uses. Those of a developer stay untouched.
    struct Inbox(String);

    impl Inbox {
        fn new() -> Self {
            Self(format!("Kept-Secret-{}@Example.com", std::process::id()))
        }

        fn emails(&self) -> Vec<(PathBuf, String)> {
            let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../dev-mail");
            let own = format!("\nTo: {}\n", self.0);
            let files = fs::read_dir(folder)
                .unwrap()
                .map(|file| file.unwrap().path());
            let read = |path: PathBuf| fs::read_to_string(&path).ok().map(|text| (path, text));
            files
                .filter_map(read)
                .filter(|(_, text)| text.contains(&own))
                .collect()
        }

        /// The code of the only email, which is removed.
        async fn code(&self, purpose: &str) -> String {
            for _ in 0..200 {
                // A file can be seen before its text is complete.
                let emails = self.emails();
                if let [(path, text)] = &emails[..]
                    && let Some((_, code)) = text.split_once("\nCode: ")
                    && code.ends_with('\n')
                {
                    assert!(text.contains(&format!("\nPurpose: {purpose}\n")), "{text}");
                    fs::remove_file(path).unwrap();
                    return code.trim_end().to_owned();
                }
                assert!(emails.len() <= 1, "more than one email");
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            panic!("no email arrived");
        }
    }

    impl Drop for Inbox {
        fn drop(&mut self) {
            for (path, _) in self.emails() {
                let _removed = fs::remove_file(path);
            }
        }
    }

    fn verify(server: SocketAddr, tokens: &Value, code: &str) -> String {
        let request = json!({ "code": code }).to_string();
        let (token, length) = (tokens["access_token"].as_str().unwrap(), request.len());
        let headers = format!(
            "Authorization: Bearer {token}\r\nContent-Type: application/json\r\n\
             Content-Length: {length}\r\n"
        );
        let path = "POST /api/v1/auth/verify-email";
        crate::common::send(server, path, &headers, &request)
    }

    fn tokens(reply: &str) -> Value {
        assert!(matches!(status(reply), 200 | 201), "{reply}");
        body(reply)["tokens"].clone()
    }

    fn not(code: &str) -> &'static str {
        if code == "999999" { "888888" } else { "999999" }
    }

    /// The whole way of a user who verifies an address on one device and forgets the password
    /// on another, with a restart of the server between email and code.
    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "needs PostgreSQL"]
    async fn a_user_verifies_an_address_and_replaces_a_password(pool: PgPool) {
        let db = Db::new(pool);
        let inbox = Inbox::new();
        let server = db.start(&DEV);
        let address = server.address();
        let login = |server, password: &str| {
            let request = json!({ "email": inbox.0, "password": password });
            post(server, "/api/v1/auth/login", &request)
        };
        let first = tokens(&post(
            address,
            "/api/v1/auth/register",
            &registration(&inbox.0),
        ));
        let verification = inbox.code("verify the email address").await;
        let wrong = not(&verification);
        assert_code(
            &verify(address, &first, wrong),
            422,
            "CODE_INVALID_OR_EXPIRED",
        );
        let reply = verify(address, &first, &verification);
        assert_eq!(
            (status(&reply), &body(&reply)["user"]["email_verified"]),
            (200, &json!(true))
        );
        let access = first["access_token"].as_str().unwrap();
        assert_code(
            &with_token(address, RESEND, access),
            409,
            "EMAIL_ALREADY_VERIFIED",
        );
        let second = tokens(&login(address, PASSWORD));

        // The email of the registration was sent less than a minute ago.
        let forgot = json!({ "email": inbox.0.to_lowercase() });
        assert_eq!(status(&post(address, FORGOT, &forgot)), 202);
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(inbox.emails().is_empty());
        db.run("UPDATE email_codes SET created_at = created_at - interval '1 minute'")
            .await;
        assert_eq!(status(&post(address, FORGOT, &forgot)), 202);
        let nobody = json!({ "email": format!("no-{}", inbox.0) });
        assert_eq!(status(&post(address, FORGOT, &nobody)), 202);
        let code = inbox.code("reset the password").await;
        let first_log = server.kill();

        let server = db.start(&DEV);
        let address = server.address();
        let reset = |code: &str| {
            let request = json!({ "email": inbox.0, "code": code, "new_password": NEW });
            post(address, RESET, &request)
        };
        assert_code(&reset(not(&code)), 422, "CODE_INVALID_OR_EXPIRED");
        assert_eq!(status(&reset(&code)), 204);
        assert_code(&reset(&code), 422, "CODE_INVALID_OR_EXPIRED");
        for tokens in [&first, &second] {
            let request = json!({ "refresh_token": tokens["refresh_token"] });
            let reply = post(address, "/api/v1/auth/refresh", &request);
            assert_code(&reply, 401, "UNAUTHENTICATED");
        }
        assert_code(&login(address, PASSWORD), 401, "INVALID_CREDENTIALS");
        tokens(&login(address, NEW));
        let second_log = server.kill();

        let stored = "SELECT concat_ws(' ', action, actor_user_id = (SELECT id FROM users))
                      FROM audit_log ORDER BY created_at";
        let stored = db.column(stored).await;
        assert_eq!(
            stored,
            ["USER_REGISTERED t", "EMAIL_VERIFIED t", "PASSWORD_RESET t"]
        );
        let ended =
            "SELECT count(*)::text FROM auth_sessions WHERE revoke_reason = 'PASSWORD_RESET'";
        assert_eq!(db.column(ended).await, ["2"]);
        assert!(inbox.emails().is_empty(), "something was sent twice");
        for log in [first_log, second_log] {
            assert!(log.contains("/api/v1/auth/password/"), "{log}");
            assert!(!log.to_lowercase().contains("kept-secret"), "{log}");
            let words: Vec<_> = log.split(|c: char| !c.is_ascii_alphanumeric()).collect();
            for code in [&*verification, &*code, wrong] {
                assert!(!words.contains(&code), "{code}: {log}");
            }
        }
        db.unused().await;
    }
}
