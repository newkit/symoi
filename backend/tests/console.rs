//! Browser console API (`/api/console/...`) against a throw-away database
//! (TEST_DATABASE_URL, see tests/common). The WebSocket is spoken by hand
//! over a real TCP connection; the ssh session test needs the disposable
//! SSH container (SYMO_TEST_TARGET=host:port:user:password).

mod common;

use axum::http::StatusCode;
use common::{admin_cookie, call, setup};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

async fn serve(app: axum::Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    addr
}

/// Sends the WebSocket handshake; returns the status code and the stream.
async fn ws_connect(addr: &str, path: &str, origin: Option<&str>) -> (u16, TcpStream) {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let origin = origin.map(|o| format!("Origin: {o}\r\n")).unwrap_or_default();
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nCookie: {}\r\n{origin}\r\n",
        admin_cookie()
    );
    s.write_all(req.as_bytes()).await.unwrap();
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        s.read_exact(&mut b).await.unwrap();
        head.push(b[0]);
    }
    let head = String::from_utf8_lossy(&head);
    let code = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    (code, s)
}

/// A masked client frame (mask key 0 keeps the payload as is).
async fn ws_send(s: &mut TcpStream, opcode: u8, payload: &[u8]) {
    let mut f = vec![0x80 | opcode];
    if payload.len() < 126 {
        f.push(0x80 | payload.len() as u8);
    } else {
        f.push(0x80 | 126);
        f.extend((payload.len() as u16).to_be_bytes());
    }
    f.extend([0, 0, 0, 0]);
    f.extend(payload);
    s.write_all(&f).await.unwrap();
}

/// Next server frame: (opcode, payload); None when the connection closed.
async fn ws_recv(s: &mut TcpStream) -> Option<(u8, Vec<u8>)> {
    let mut h = [0u8; 2];
    s.read_exact(&mut h).await.ok()?;
    let mut len = (h[1] & 0x7f) as usize;
    if len == 126 {
        let mut l = [0u8; 2];
        s.read_exact(&mut l).await.ok()?;
        len = u16::from_be_bytes(l) as usize;
    } else if len == 127 {
        let mut l = [0u8; 8];
        s.read_exact(&mut l).await.ok()?;
        len = u64::from_be_bytes(l) as usize;
    }
    let mut p = vec![0u8; len];
    s.read_exact(&mut p).await.ok()?;
    Some((h[0] & 0x0f, p))
}

/// One test: every test wipes the shared database schema.
#[tokio::test]
async fn console_api() {
    info_and_upgrade_checks().await;
    ssh_session_over_the_websocket().await;
}

async fn info_and_upgrade_checks() {
    let Some((app, pool, _)) = setup().await else { return };
    let (_, srv) = call(&app, "POST", "/api/servers", Some(json!({"name": "c1", "hostname": "10.0.0.9", "port": 2200, "username": "ops", "auth_method": "password", "password": "pw"}))).await;
    let sid = srv["id"].as_i64().unwrap();

    let (s, v) = call(&app, "GET", &format!("/api/console/{sid}"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["target"], "ops@10.0.0.9:2200");
    assert_eq!(v["mosh_remote"], Value::Null, "no package inventory yet");
    assert_eq!(v["idle_timeout_secs"], 1800);
    assert!(v.get("password").is_none(), "{v}");
    sqlx::query("INSERT INTO results (server_id, kind, data) VALUES ($1, 'packages', $2)")
        .bind(sid)
        .bind(json!({"count": 2, "packages": [{"name": "bash", "version": "5"}, {"name": "mosh", "version": "1.4"}]}))
        .execute(&pool)
        .await
        .unwrap();
    let (_, v) = call(&app, "GET", &format!("/api/console/{sid}"), None).await;
    assert_eq!(v["mosh_remote"], true);
    let (s, _) = call(&app, "GET", "/api/console/99999", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let addr = serve(app).await;
    let (code, _) = ws_connect(&addr, &format!("/api/console/{sid}/ws"), Some("https://evil.example")).await;
    assert_eq!(code, 403, "cross-site WebSocket");
    let (code, _) = ws_connect(&addr, &format!("/api/console/{sid}/ws?mode=telnet"), None).await;
    assert_eq!(code, 400);
    let (code, _) = ws_connect(&addr, "/api/console/99999/ws", None).await;
    assert_eq!(code, 404);
    // an unsafe host name never reaches ssh
    sqlx::query("UPDATE servers SET hostname = '-oProxyCommand=x' WHERE id = $1").bind(sid).execute(&pool).await.unwrap();
    let (code, _) = ws_connect(&addr, &format!("/api/console/{sid}/ws"), None).await;
    assert_eq!(code, 400);
}

async fn ssh_session_over_the_websocket() {
    let Ok(spec) = std::env::var("SYMO_TEST_TARGET") else { return };
    let Some((app, pool, _)) = setup().await else { return };
    let p: Vec<&str> = spec.splitn(4, ':').collect();
    let (_, srv) = call(&app, "POST", "/api/servers", Some(json!({"name": "target", "hostname": p[0], "port": p[1].parse::<u16>().unwrap(), "username": p[2], "auth_method": "password", "password": p[3]}))).await;
    let sid = srv["id"].as_i64().expect("server");
    let addr = serve(app).await;
    let (code, mut ws) = ws_connect(&addr, &format!("/api/console/{sid}/ws?mode=ssh&cols=100&rows=30"), Some(&format!("http://{addr}"))).await;
    assert_eq!(code, 101);
    ws_send(&mut ws, 1, br#"{"type":"resize","cols":120,"rows":40}"#).await;
    ws_send(&mut ws, 2, b"stty size; echo symoi-$((6*7)); exit 0\r").await;
    let mut out = String::new();
    let mut exit: Option<Value> = None;
    let r = tokio::time::timeout(Duration::from_secs(30), async {
        while let Some((op, data)) = ws_recv(&mut ws).await {
            match op {
                2 => out.push_str(&String::from_utf8_lossy(&data)),
                1 => {
                    let v: Value = serde_json::from_slice(&data).unwrap();
                    if v["type"] == "exit" {
                        exit = Some(v);
                    }
                }
                8 => break,
                _ => {}
            }
        }
    })
    .await;
    assert!(r.is_ok(), "timed out: {out}");
    assert!(out.contains("symoi-42"), "{out}");
    assert!(out.contains("40 120"), "resize reached the pty: {out}");
    assert_eq!(exit.expect("exit message")["code"], 0);
    // both ends are audited
    tokio::time::sleep(Duration::from_millis(300)).await;
    let actions: Vec<String> = sqlx::query_scalar("SELECT action FROM audit_log WHERE action LIKE 'console_%' ORDER BY id").fetch_all(&pool).await.unwrap();
    assert_eq!(actions, ["console_opened", "console_closed"]);
}
