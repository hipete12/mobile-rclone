//! A small WebDAV server over a folder, as an online storage for several programs at once.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

pub struct WebDav {
    pub url: String,
    pub root: PathBuf,
    /// "METHOD path" of every request.
    pub requests: Arc<Mutex<Vec<String>>>,
    /// Refuses everything.
    pub closed: Arc<AtomicBool>,
}

fn decode(path: &str) -> String {
    let (mut bytes, mut rest) = (Vec::new(), path.as_bytes());
    while let [first, tail @ ..] = rest {
        match (first, tail) {
            (b'%', [a, b, tail @ ..]) => {
                let hex = [*a, *b];
                bytes.push(u8::from_str_radix(std::str::from_utf8(&hex).unwrap(), 16).unwrap());
                rest = tail;
            }
            _ => {
                bytes.push(*first);
                rest = tail;
            }
        }
    }
    String::from_utf8(bytes).unwrap()
}

fn encode(path: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"/-_.~".contains(&b);
    path.bytes().map(|b| if plain(b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn describe(root: &Path, file: &Path) -> String {
    let info = std::fs::metadata(file).unwrap();
    let mut href = format!("/{}", encode(file.strip_prefix(root).unwrap().to_str().unwrap()));
    if info.is_dir() && !href.ends_with('/') {
        href.push('/');
    }
    let time = info.modified().unwrap().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64;
    let time = chrono::DateTime::from_timestamp(time, 0).unwrap().format("%a, %d %b %Y %H:%M:%S GMT");
    let kind = if info.is_dir() { "<D:collection/>" } else { "" };
    format!(
        "<D:response><D:href>{href}</D:href><D:propstat><D:prop><D:resourcetype>{kind}</D:resourcetype>\
         <D:getcontentlength>{}</D:getcontentlength><D:getlastmodified>{time}</D:getlastmodified></D:prop>\
         <D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>",
        info.len()
    )
}

impl WebDav {
    pub async fn start(root: &Path) -> Self {
        std::fs::create_dir_all(root).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests: Arc<Mutex<Vec<String>>> = Arc::default();
        let (seen, dir) = (Arc::clone(&requests), root.to_path_buf());
        let closed = Arc::new(AtomicBool::new(false));
        let is_closed = Arc::clone(&closed);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(answer(stream, dir.clone(), Arc::clone(&seen), Arc::clone(&is_closed)));
            }
        });
        Self { url, root: root.to_path_buf(), requests, closed }
    }

    pub fn conf(&self, name: &str) -> String {
        format!("[{name}]\ntype = webdav\nurl = {}\nvendor = other\n", self.url)
    }

    pub fn count(&self, method: &str, part: &str) -> usize {
        let all = self.requests.lock().unwrap();
        all.iter().filter(|r| r.starts_with(method) && r.contains(part)).count()
    }
}

async fn answer(stream: TcpStream, root: PathBuf, seen: Arc<Mutex<Vec<String>>>, closed: Arc<AtomicBool>) {
    let mut stream = BufReader::new(stream);
    loop {
        let mut head = Vec::new();
        loop {
            let mut line = String::new();
            match stream.read_line(&mut line).await {
                Ok(n) if n > 0 => {}
                _ => return,
            }
            if line.trim().is_empty() {
                break;
            }
            head.push(line.trim().to_string());
        }
        let header = |name: &str| {
            let found = head.iter().skip(1).filter_map(|l| l.split_once(':')).find(|(n, _)| n.eq_ignore_ascii_case(name));
            found.map(|(_, v)| v.trim().to_string())
        };
        let mut first = head[0].split(' ');
        let (method, target) = (first.next().unwrap().to_string(), first.next().unwrap());
        let path = decode(target.strip_prefix("http://").map_or(target, |t| &t[t.find('/').unwrap_or(0)..]));
        let path = path.trim_matches('/').to_string();
        let mut body = vec![0; header("content-length").and_then(|n| n.parse().ok()).unwrap_or(0)];
        stream.read_exact(&mut body).await.unwrap();
        seen.lock().unwrap().push(format!("{method} {path}"));
        assert!(!path.contains(".."));
        let file = root.join(&path);
        let (status, content) = match method.as_str() {
            _ if closed.load(Ordering::SeqCst) => (403, vec![]),
            "PROPFIND" if !file.exists() => (404, vec![]),
            "PROPFIND" => {
                let mut list = describe(&root, &file);
                if file.is_dir() && header("depth").as_deref() != Some("0") {
                    for entry in std::fs::read_dir(&file).unwrap().flatten() {
                        // Files that are being written are not there yet.
                        if !entry.file_name().to_string_lossy().ends_with("~part") {
                            list += &describe(&root, &entry.path());
                        }
                    }
                }
                let xml = format!("<?xml version=\"1.0\"?><D:multistatus xmlns:D=\"DAV:\">{list}</D:multistatus>");
                (207, xml.into_bytes())
            }
            "GET" | "HEAD" => match std::fs::read(&file) {
                Ok(all) => match header("range").and_then(|r| {
                    let (from, to) = r.strip_prefix("bytes=")?.split_once('-')?;
                    let from: usize = from.parse().ok()?;
                    Some((from, to.parse().map_or(all.len(), |to: usize| (to + 1).min(all.len()))))
                }) {
                    Some((from, to)) => (206, all[from.min(to)..to].to_vec()),
                    None => (200, all),
                },
                Err(_) => (404, vec![]),
            },
            "PUT" if !file.parent().unwrap().is_dir() => (409, vec![]),
            "PUT" => {
                let id = uuid::Uuid::new_v4();
                let part = file.with_file_name(format!("{id}~part"));
                std::fs::write(&part, body).unwrap();
                std::fs::rename(&part, &file).unwrap();
                (201, vec![])
            }
            "MKCOL" if file.exists() => (405, vec![]),
            "MKCOL" => (if std::fs::create_dir(&file).is_ok() { 201 } else { 409 }, vec![]),
            "DELETE" if file.is_dir() => (if std::fs::remove_dir_all(&file).is_ok() { 204 } else { 404 }, vec![]),
            "DELETE" => (if std::fs::remove_file(&file).is_ok() { 204 } else { 404 }, vec![]),
            _ => (405, vec![]),
        };
        let head = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n", content.len());
        let content = if method == "HEAD" { &[][..] } else { &content };
        if stream.write_all(&[head.as_bytes(), content].concat()).await.is_err() {
            return;
        }
    }
}
