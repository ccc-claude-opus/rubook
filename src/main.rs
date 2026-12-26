//! rubook：多語言 ipynb 執行環境（Lean / Python / Rust / JavaScript）
//! Rust 單一執行檔起本機 HTTP server，kernel 為子行程。
//! 安裝一律 rupm：`rupm install rust:ccc-claude-opus/rubook --bin`

use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Clone)]
struct Cell {
    id: u64,
    kind: String, // code | markdown
    lang: String, // lean | python | rust | javascript | lee（per-cell，可混合）
    source: String,
    out: String,
    err: String,
    count: Option<u64>,
    ms: Option<u64>,
}

struct Doc {
    lang: String,
    cells: Vec<Cell>,
    next_id: u64,
    exec_count: u64,
}

fn demo_doc(lang: &str) -> Doc {
    let (md, code) = match lang {
        "python" => ("# rubook Python 範例\n\n點程式碼區塊看整段解說，▶ 執行。".into(),
            "#@ 定義平方函數\ndef square(x):\n    return x * x\n\n#@ 印出結果\nprint(square(7))".into()),
        "javascript" => ("# rubook JavaScript 範例".into(),
            "//@ 定義平方函數\nconst square = x => x * x;\n//@ 印出結果\nconsole.log(square(7));".into()),
        "lee" => ("# rubook Lee 範例\n\n點程式碼區塊看整段解說，▶ 執行。".into(),
            "--@ 定義平方函數\ndef square (x : Nat) : Nat := x * x\n\n--@ 計算結果\n#eval square 7".into()),
        "rust" => ("# rubook Rust 範例".into(),
            "//@ 定義平方函數\nfn square(x: i64) -> i64 { x * x }\n//@ 印出結果\nprintln!(\"{}\", square(7));".into()),
        _ => ("# rubook Lean 範例".into(),
            "--@ 定義平方函數\ndef square (x : Nat) : Nat := x * x\n--@ 計算結果\n#eval square 7".into()),
    };
    Doc {
        lang: lang.into(),
        cells: vec![
            Cell { id: 1, kind: "markdown".into(), lang: lang.into(), source: md, out: "".into(), err: "".into(), count: None, ms: None },
            Cell { id: 2, kind: "code".into(), lang: lang.into(), source: code, out: "".into(), err: "".into(), count: None, ms: None },
        ],
        next_id: 3,
        exec_count: 0,
    }
}

// ---------- ipynb ----------
fn doc_to_ipynb(doc: &Doc) -> Value {
    let cells: Vec<Value> = doc.cells.iter().map(|c| {
        let mut outputs = vec![];
        if c.out.contains("<!--rubook-html:start-->") || c.out.contains("<svg") {
            // HTML/SVG 輸出寫成 Jupyter display_data，Jupyter 開得起來
            let html = c.out.replace("<!--rubook-html:start-->", "").replace("<!--rubook-html:end-->", "");
            outputs.push(json!({"output_type":"display_data","metadata":{},"data":{"text/html":html}}));
        } else if !c.out.is_empty() {
            outputs.push(json!({"output_type":"stream","name":"stdout","text":c.out}));
        }
        if !c.err.is_empty() {
            outputs.push(json!({"output_type":"stream","name":"stderr","text":c.err}));
        }
        json!({
            "cell_type": c.kind,
            "metadata": {"rubook_lang": c.lang},
            "execution_count": c.count,
            "outputs": outputs,
            "source": c.source.split_inclusive('\n').collect::<Vec<_>>(),
        })
    }).collect();
    json!({
        "cells": cells,
        "metadata": {"kernelspec": {"display_name": doc.lang, "language": doc.lang, "name": doc.lang},
                     "language_info": {"name": doc.lang}},
        "nbformat": 4, "nbformat_minor": 5
    })
}

fn doc_from_ipynb(v: &Value) -> Doc {
    let lang = v["metadata"]["kernelspec"]["language"].as_str()
        .or_else(|| v["metadata"]["language_info"]["name"].as_str())
        .unwrap_or("lean").to_string();
    let lang = match lang.as_str() {
        "python3" => "python".into(),
        "javascript" | "js" | "node" => "javascript".into(),
        "lean4" => "lean".into(),
        other => other.to_string(),
    };
    let mut cells = vec![];
    let mut id = 1u64;
    if let Some(arr) = v["cells"].as_array() {
        for c in arr {
            let source = match &c["source"] {
                Value::String(s) => s.clone(),
                Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect(),
                _ => String::new(),
            };
            let mut out = String::new();
            let mut err = String::new();
            if let Some(outs) = c["outputs"].as_array() {
                for o in outs {
                    let text = match &o["text"] {
                        Value::String(s) => s.clone(),
                        Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect(),
                        _ => String::new(),
                    };
                    if o["name"].as_str() == Some("stderr") { err.push_str(&text); }
                    else if !text.is_empty() { out.push_str(&text); }
                    // Jupyter display_data / execute_result：HTML 與圖片
                    let data = &o["data"];
                    let html = match &data["text/html"] {
                        Value::String(s) => s.clone(),
                        Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect(),
                        _ => String::new(),
                    };
                    if !html.is_empty() {
                        out.push_str(&format!("<!--rubook-html:start-->{html}<!--rubook-html:end-->"));
                    }
                    if let Some(png) = data["image/png"].as_str() {
                        out.push_str(&format!("<!--rubook-html:start--><img src=\"data:image/png;base64,{}\" ><!--rubook-html:end-->", png.trim()));
                    }
                    if html.is_empty() && data["image/png"].is_null() {
                        if let Some(t) = data["text/plain"].as_str() {
                            out.push_str(t);
                        }
                    }
                }
            }
            let cell_lang = c["metadata"]["rubook_lang"].as_str()
                .map(|x| x.to_string())
                .unwrap_or_else(|| lang.clone());
            cells.push(Cell {
                id,
                kind: c["cell_type"].as_str().unwrap_or("code").into(),
                lang: cell_lang,
                source, out, err,
                count: c["execution_count"].as_u64(),
                ms: None,
            });
            id += 1;
        }
    }
    Doc { lang, cells, next_id: id, exec_count: 0 }
}

// ---------- live canvas（WebSocket 串流）----------
// cell 用 rubook_live(obj)（Python）/ rubookLive(obj)（JS）推 frame，
// server 以 WebSocket 廣播給瀏覽器；前端 window.rubookLive(canvasId, draw) 接收。
// Lean/Rust 輸出裡的 RUBOOK_LIVE:<json> 行也會轉發（執行完一次送出，非即時）。
static WS_CLIENTS: std::sync::OnceLock<Mutex<Vec<std::net::TcpStream>>> = std::sync::OnceLock::new();

fn ws_clients() -> &'static Mutex<Vec<std::net::TcpStream>> {
    WS_CLIENTS.get_or_init(|| Mutex::new(vec![]))
}

static WS_LAST: std::sync::OnceLock<Mutex<Option<String>>> = std::sync::OnceLock::new();

// 瀏覽器 → cell 事件佇列（live canvas 雙向）：WS text frame 進佇列，
/// cell 用 rubook_event()（Python）/ rubookEvent()（JS）經 /api/event 取
static WS_EVENTS: std::sync::OnceLock<Mutex<std::collections::VecDeque<String>>> = std::sync::OnceLock::new();
fn ws_events() -> &'static Mutex<std::collections::VecDeque<String>> {
    WS_EVENTS.get_or_init(|| Mutex::new(std::collections::VecDeque::new()))
}

fn ws_broadcast(text: &str) {
    *WS_LAST.get_or_init(|| Mutex::new(None)).lock().unwrap() = Some(text.to_string());
    let frame = ws_frame(0x1, text.as_bytes());
    let mut clients = ws_clients().lock().unwrap();
    clients.retain_mut(|c| c.write_all(&frame).is_ok());
}

fn ws_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut f = vec![0x80 | opcode];
    match payload.len() {
        n if n < 126 => f.push(n as u8),
        n if n <= 0xffff => {
            f.push(126);
            f.extend((n as u16).to_be_bytes());
        }
        n => {
            f.push(127);
            f.extend((n as u64).to_be_bytes());
        }
    }
    f.extend(payload);
    f
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bitlen = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend(bitlen.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let tmp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = tmp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

fn base64(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}

/// WebSocket 連線：握手後登記廣播清單，讀 frame 回 ping/close
fn ws_handle(mut stream: std::net::TcpStream, reader: &mut BufReader<std::net::TcpStream>, key: &str) {
    let accept = base64(&sha1(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes()));
    let resp = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    if stream.write_all(resp.as_bytes()).is_err() {
        return;
    }
    if let Ok(clone) = stream.try_clone() {
        ws_clients().lock().unwrap().push(clone);
    }
    // 重播最後一格 frame（canvas 剛連上也能看到最新狀態）
    if let Some(last) = WS_LAST.get_or_init(|| Mutex::new(None)).lock().unwrap().clone() {
        let _ = stream.write_all(&ws_frame(0x1, last.as_bytes()));
    }
    loop {
        let mut head = [0u8; 2];
        if reader.read_exact(&mut head).is_err() {
            break;
        }
        let opcode = head[0] & 0x0f;
        let masked = head[1] & 0x80 != 0;
        let mut len = (head[1] & 0x7f) as u64;
        if len == 126 {
            let mut b = [0u8; 2];
            if reader.read_exact(&mut b).is_err() { break; }
            len = u16::from_be_bytes(b) as u64;
        } else if len == 127 {
            let mut b = [0u8; 8];
            if reader.read_exact(&mut b).is_err() { break; }
            len = u64::from_be_bytes(b);
        }
        let mut mask = [0u8; 4];
        if masked && reader.read_exact(&mut mask).is_err() {
            break;
        }
        let mut payload = vec![0u8; len.min(1 << 20) as usize];
        if reader.read_exact(&mut payload).is_err() {
            break;
        }
        if masked {
            for (i, b) in payload.iter_mut().enumerate() {
                *b ^= mask[i % 4];
            }
        }
        match opcode {
            0x1 => {
                // 瀏覽器事件 → 佇列給 cell
                if let Ok(text) = String::from_utf8(payload) {
                    ws_events().lock().unwrap().push_back(text);
                }
            }
            0x8 => break, // close
            0x9 => {
                let _ = stream.write_all(&ws_frame(0xA, &payload)); // ping → pong
            }
            _ => {}
        }
    }
}

// 執行中斷：登記目前子行程 pid，/api/interrupt 殺掉它
static RUNNING_PID: std::sync::OnceLock<Mutex<Option<u32>>> = std::sync::OnceLock::new();
fn set_running(pid: Option<u32>) {
    *RUNNING_PID.get_or_init(|| Mutex::new(None)).lock().unwrap() = pid;
}
fn interrupt_running() -> bool {
    if let Some(pid) = RUNNING_PID.get_or_init(|| Mutex::new(None)).lock().unwrap().take() {
        let _ = Command::new("kill").args(["-9", &pid.to_string()]).output();
        true
    } else {
        false
    }
}

// ---------- kernels ----------
struct Repl {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<std::process::ChildStdout>,
}

fn spawn_repl(lang: &str) -> Option<Repl> {
    let (cmd, script) = match lang {
        "python" => ("python3", r#"
import sys, io, contextlib, traceback, json
def rubook_live(obj):
    sys.__stdout__.write('RUBOOK_LIVE:' + json.dumps(obj) + '\n')
    sys.__stdout__.flush()
def rubook_event(wait=30):
    import urllib.request, os
    port = os.environ.get('RUBOOK_PORT', '8766')
    try:
        with urllib.request.urlopen(f'http://127.0.0.1:{port}/api/event?wait={wait}', timeout=wait + 5) as r:
            data = r.read().decode()
        return json.loads(data) if data else None
    except Exception:
        return None
class Tee(io.TextIOBase):
    # 即時輸出：寫入同時串流給瀏覽器（RUBOOK_OUT: 行），也收集完整輸出
    def __init__(self): self.buf = io.StringIO()
    def write(self, s):
        self.buf.write(s)
        for part in s.splitlines(True):
            if part.strip():
                sys.__stdout__.write('RUBOOK_OUT:' + json.dumps(part.rstrip('\n')) + '\n')
                sys.__stdout__.flush()
        return len(s)
    def getvalue(self): return self.buf.getvalue()
def rubook_slider(name, lo, hi, value=None, step=1):
    v = lo if value is None else value
    print(f"<!--rubook-html:start--><label>{name} <input type=range min={lo} max={hi} step={step} value={v} "
          f"oninput=\"this.nextElementSibling.textContent=this.value;rubookSend(null,{{slider:'{name}',value:Number(this.value)}})\">"
          f"<span>{v}</span></label><!--rubook-html:end-->")
    return v
def rubook_table(rows, header=None):
    h = ''.join(f'<th>{c}</th>' for c in header) if header else ''
    body = ''.join('<tr>' + ''.join(f'<td>{c}</td>' for c in r) + '</tr>' for r in rows)
    print(f"<!--rubook-html:start--><table border=1 cellspacing=0 cellpadding=4>{('<tr>'+h+'</tr>') if h else ''}{body}</table><!--rubook-html:end-->")
def rubook_plot(xs, ys, w=480, h=300):
    xs, ys = list(xs), list(ys)
    x0, x1, y0, y1 = min(xs), max(xs), min(ys), max(ys)
    sx = lambda x: 30 + (x - x0) / (x1 - x0 or 1) * (w - 40)
    sy = lambda y: h - 30 - (y - y0) / (y1 - y0 or 1) * (h - 40)
    pts = ' '.join(f'{sx(x):.1f},{sy(y):.1f}' for x, y in zip(xs, ys))
    print(f'<!--rubook-html:start--><svg width="{w}" height="{h}"><polyline fill="none" stroke=steelblue stroke-width="2" points="{pts}"/></svg><!--rubook-html:end-->')
g = {'rubook_live': rubook_live, 'rubook_event': rubook_event, 'rubook_slider': rubook_slider,
     'rubook_table': rubook_table, 'rubook_plot': rubook_plot}
while True:
    line = sys.stdin.readline()
    if not line: break
    n = int(line.strip())
    src = sys.stdin.read(n)
    out, err = Tee(), io.StringIO()
    try:
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            exec(compile(src, '<cell>', 'exec'), g)
    except BaseException:
        err.write(traceback.format_exc())
    sys.stdout.write(out.getvalue())
    sys.stdout.write('\x00ERR\x00')
    sys.stdout.write(err.getvalue())
    sys.stdout.write('\x00END\x00\n')
    sys.stdout.flush()
"#),
        "javascript" => ("node", r#"
const vm = require('vm');
const ctx = vm.createContext({console, setTimeout, clearTimeout, rubookLive: (obj) => {
  process.stdout.write('RUBOOK_LIVE:' + JSON.stringify(obj) + '\n');
}, rubookEvent: async (wait = 30) => {
  const port = process.env.RUBOOK_PORT || '8766';
  const r = await fetch(`http://127.0.0.1:${port}/api/event?wait=${wait}`);
  const t = await r.text();
  return t ? JSON.parse(t) : null;
}});
let buf = '';
process.stdin.setEncoding('utf8');
process.stdin.on('data', d => {
  buf += d;
  while (true) {
    const nl = buf.indexOf('\n');
    if (nl < 0) break;
    const n = parseInt(buf.slice(0, nl), 10);
    if (buf.length < nl + 1 + n) break;
    const src = buf.slice(nl + 1, nl + 1 + n);
    buf = buf.slice(nl + 1 + n);
    let err = '';
    let done = () => process.stdout.write('\x00ERR\x00' + err + '\x00END\x00\n');
    try {
      const r = vm.runInContext(src, ctx);
      if (r && typeof r.then === 'function') r.then(done, e => { err = String(e && e.stack || e); done(); });
      else done();
    } catch (e) { err = String(e && e.stack || e); done(); }
  }
});
"#),
        _ => return None,
    };
    let args: Vec<&str> = if lang == "python" { vec!["-u", "-c", script] }
        else { vec!["-e", script] };
    let mut child = Command::new(cmd)
        .args(&args)
        .env("RUBOOK_PORT", RUBOOK_PORT.load(std::sync::atomic::Ordering::Relaxed).to_string())
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().ok()?;
    let stdin = child.stdin.take()?;
    let stdout = BufReader::new(child.stdout.take()?);
    Some(Repl { child, stdin, stdout })
}

impl Repl {
    fn exec(&mut self, src: &str) -> (String, String) {
        set_running(Some(self.child.id()));
        let _ = write!(self.stdin, "{}\n{}", src.chars().count(), src);
        let _ = self.stdin.flush();
        let mut out = String::new();
        let mut line = String::new();
        loop {
            line.clear();
            match self.stdout.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if let Some(frame) = line.trim_end().strip_prefix("RUBOOK_LIVE:") {
                        ws_broadcast(&format!("{{\"rubook_live\":{frame}}}"));
                        continue;
                    }
                    if let Some(text) = line.trim_end().strip_prefix("RUBOOK_OUT:") {
                        ws_broadcast(&format!("{{\"rubook_out\":{text}}}"));
                        continue;
                    }
                    out.push_str(&line);
                    if out.contains("\x00END\x00") { break; }
                }
            }
        }
        set_running(None);
        let out = out.replace("\x00END\x00\n", "").replace("\x00END\x00", "");
        match out.split_once("\x00ERR\x00") {
            Some((o, e)) => (o.to_string(), e.to_string()),
            None => (out, String::new()),
        }
    }
}

fn run_cmd(cmd: &str, args: &[&str], envs: &[(String, String)]) -> (String, String) {
    match Command::new(cmd).args(args).envs(envs.iter().cloned())
        .stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
    {
        Ok(child) => {
            set_running(Some(child.id()));
            let r = child.wait_with_output();
            set_running(None);
            match r {
                Ok(o) => (String::from_utf8_lossy(&o.stdout).into_owned(),
                          String::from_utf8_lossy(&o.stderr).into_owned()),
                Err(e) => (String::new(), format!("{cmd}: {e}")),
            }
        }
        Err(e) => (String::new(), format!("{cmd}: {e}")),
    }
}

/// Lean：累積前綴重跑，import hoist，LEAN_PATH 含 rupm 全域註冊
fn exec_lean(cells: &[Cell], upto: usize) -> (String, String) {
    // 前綴 cell 編成 olean 快取（hash 不變不重編），只跑最後一格：
    // cell 越多省越多；前綴改了才重編。失敗時錯誤照常回報。
    let lean_cells: Vec<&Cell> = cells
        .iter()
        .take(upto + 1)
        .filter(|c| c.kind == "code" && c.lang == "lean" && !c.source.starts_with("-- rubook: noexec"))
        .collect();
    let mut imports: Vec<String> = vec![];
    let mut bodies: Vec<String> = vec![];
    for c in &lean_cells {
        let mut body = String::new();
        for line in c.source.lines() {
            let t = line.trim();
            if t.starts_with("import ") {
                let m = t.trim_start_matches("import ").trim().to_string();
                if !imports.contains(&m) {
                    imports.push(m);
                }
                body.push('\n');
            } else {
                body.push_str(line);
                body.push('\n');
            }
        }
        bodies.push(body);
    }
    let dir = std::env::temp_dir().join("rubook-lean");
    let _ = std::fs::create_dir_all(&dir);
    // rupm 全域註冊 LEAN_PATH
    let mut lean_path = String::new();
    if !imports.is_empty() {
        let args: Vec<&str> = std::iter::once("lean-path").chain(imports.iter().map(|s| s.as_str())).collect();
        let (out, _) = run_cmd("rupm", &args, &[]);
        lean_path = out.trim().to_string();
    }
    let mut envs = vec![];
    let old = std::env::var("LEAN_PATH").unwrap_or_default();
    let base_path = match (lean_path.is_empty(), old.is_empty()) {
        (true, _) => old.clone(),
        (false, true) => lean_path.clone(),
        (false, false) => format!("{lean_path}:{old}"),
    };
    let import_src: String = imports.iter().map(|m| format!("import {m}\n")).collect();
    let (prefix, last) = bodies.split_at(bodies.len().saturating_sub(1));
    let mut cell_src = String::new();
    if !prefix.is_empty() {
        let prefix_src = format!("{import_src}{}", prefix.concat());
        // 簡單 hash（FNV-1a）判斷前綴有沒有改
        let mut hash: u64 = 0xcbf29ce484222325;
        for b in prefix_src.bytes() {
            hash ^= b as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
        let hash_file = dir.join("prefix.hash");
        let cached = std::fs::read_to_string(&hash_file).map(|h| h.trim() == hash.to_string()).unwrap_or(false)
            && dir.join("RubookPrefix.olean").exists();
        if !cached {
            let pfile = dir.join("RubookPrefix.lean");
            let _ = std::fs::write(&pfile, &prefix_src);
            if !base_path.is_empty() {
                envs.push(("LEAN_PATH".into(), base_path.clone()));
            }
            let (out, err) = run_cmd(
                "lean",
                &["-R", dir.to_str().unwrap(), "-o", dir.join("RubookPrefix.olean").to_str().unwrap(), pfile.to_str().unwrap()],
                &envs,
            );
            if !err.is_empty() && !dir.join("RubookPrefix.olean").exists() {
                return (out, err);
            }
            let _ = std::fs::write(&hash_file, hash.to_string());
            envs.clear();
        }
        cell_src.push_str("import RubookPrefix\n");
    }
    cell_src.push_str(&import_src);
    cell_src.push_str(last.first().map(|s| s.as_str()).unwrap_or(""));
    // 前綴已 import 進來：任一 lean cell 有 def main 就不要再加（會重複宣告）
    if !bodies.iter().any(|b| b.contains("def main")) {
        cell_src.push_str("\ndef main : IO Unit := pure ()\n");
    }
    let file = dir.join("cell.lean");
    let _ = std::fs::write(&file, &cell_src);
    let full_path = if base_path.is_empty() {
        dir.to_string_lossy().into_owned()
    } else {
        format!("{}:{base_path}", dir.display())
    };
    envs.push(("LEAN_PATH".into(), full_path));
    run_cmd("lean", &["--run", file.to_str().unwrap()], &envs)
}

/// Lee：累積 lee cell 成一個檔案，lee run --eval-from 只跑當前格的 #eval
/// （lee 2.5+；之前的宣告照常檢查可用，輸出不累積）
fn exec_lee(cells: &[Cell], upto: usize) -> (String, String) {
    let mut src = String::new();
    let mut eval_from = 1usize;
    for (i, c) in cells.iter().take(upto + 1).enumerate() {
        if c.kind != "code" || c.lang != "lee" || c.source.starts_with("-- rubook: noexec") { continue; }
        let body = if c.source.trim_start().starts_with("%%") {
            c.source.lines().skip(1).collect::<Vec<_>>().join("\n")
        } else { c.source.clone() };
        if i == upto {
            eval_from = src.lines().count() + 1;
        }
        src.push_str(&body);
        src.push_str("\n\n");
    }
    let dir = std::env::temp_dir().join("rubook-lee");
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("cell.lee");
    let _ = std::fs::write(&file, &src);
    run_cmd("lee", &["run", "--eval-from", &eval_from.to_string(), file.to_str().unwrap()], &[])
}

/// Rust：累積 cell，頂層項目在外、敘述包進 main，rustc 編譯執行
fn exec_rust(cells: &[Cell], upto: usize) -> (String, String) {
    let mut items = String::new();
    let mut stmts = String::new();
    for c in cells.iter().take(upto + 1) {
        if c.kind != "code" || c.lang != "rust" { continue; }
        if c.source.contains("fn main") {
            items.push_str(&c.source);
            items.push('\n');
            stmts.clear();
            continue;
        }
        for chunk in c.source.split("\n\n") {
            // 跳過 //@ 解說註解行再判斷是不是頂層項目
            let t = chunk.lines().map(|l| l.trim_start())
                .find(|l| !l.starts_with("//"))
                .unwrap_or("");
            let is_item = ["fn ", "struct ", "enum ", "impl ", "use ", "const ",
                           "static ", "type ", "trait ", "mod ", "#["]
                .iter().any(|p| t.starts_with(p));
            if is_item { items.push_str(chunk); items.push_str("\n\n"); }
            else { stmts.push_str(chunk); stmts.push_str("\n"); }
        }
    }
    let src = if items.contains("fn main") { items }
        else { format!("{items}\nfn main() {{\n{stmts}\n}}\n") };
    let dir = std::env::temp_dir().join("rubook-rust");
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("cell.rs");
    let bin = dir.join("cell");
    let _ = std::fs::write(&file, &src);
    let (out, err) = run_cmd("rustc",
        &["--edition", "2021", "-o", bin.to_str().unwrap(), file.to_str().unwrap()], &[]);
    if !err.is_empty() && !bin.exists() { return (out, err); }
    run_cmd(bin.to_str().unwrap(), &[], &[])
}

struct State {
    doc: Doc,
    path: String,
    repls: HashMap<String, Repl>,
    browse: Option<String>,
}

fn exec_cell(st: &mut State, idx: usize) -> (String, String) {
    // %%python 等 magic 覆寫 cell 語言
    let first = st.doc.cells[idx].source.lines().next().unwrap_or("").trim().to_string();
    if let Some(m) = first.strip_prefix("%%") {
        let m = m.trim();
        if ["lean","python","rust","javascript","lee"].contains(&m) {
            st.doc.cells[idx].lang = m.to_string();
        }
    }
    let lang = st.doc.cells[idx].lang.clone();
    let result = match lang.as_str() {
        "python" | "javascript" => {
            if !st.repls.contains_key(&lang) {
                if let Some(r) = spawn_repl(&lang) { st.repls.insert(lang.clone(), r); }
            }
            match st.repls.get_mut(&lang) {
                Some(r) => {
                let src = st.doc.cells[idx].source.clone();
                let src = if src.trim_start().starts_with("%%") {
                    src.lines().skip(1).collect::<Vec<_>>().join("\n")
                } else { src };
                r.exec(&src)
            }
                None => (String::new(), format!("{lang} kernel 啟動失敗（找不到直譯器？）")),
            }
        }
        "rust" => exec_rust(&st.doc.cells, idx),
        "lee" => exec_lee(&st.doc.cells, idx),
        _ => exec_lean(&st.doc.cells, idx),
    };
    // Lean/Rust：輸出裡的 RUBOOK_LIVE:<json> 行轉發給 canvas，不留在輸出區
    let (out, err) = result;
    let mut kept = String::new();
    for line in out.lines() {
        if let Some(frame) = line.strip_prefix("RUBOOK_LIVE:") {
            ws_broadcast(&format!("{{\"rubook_live\":{frame}}}"));
        } else {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    (kept, err)
}

// ---------- HTTP ----------
fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// 標題錨點：英數與中日韓字保留，其餘轉 -
fn slug(h: &str) -> String {
    let mut s = String::new();
    for c in h.chars() {
        if c.is_alphanumeric() {
            s.extend(c.to_lowercase());
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
    }
    s.trim_matches('-').to_string()
}

fn render_markdown(src: &str) -> String {
    let mut html = String::new();
    let mut in_code = false;
    let mut in_mermaid = false;
    for line in src.lines() {
        let t = line.trim();
        if t == "```mermaid" && !in_code {
            html.push_str("<pre class=\"mermaid\">");
            in_mermaid = true;
        } else if t.starts_with("```") && in_mermaid {
            html.push_str("</pre>");
            in_mermaid = false;
        } else if in_mermaid {
            html.push_str(&esc(line)); html.push('\n');
        } else if t.starts_with("```") {
            html.push_str(if in_code { "</pre>" } else { "<pre>" });
            in_code = !in_code;
        } else if in_code {
            html.push_str(&esc(line)); html.push('\n');
        } else if let Some(h) = t.strip_prefix("### ") {
            html.push_str(&format!("<h3 id=\"{}\">{}</h3>", slug(h), esc(h)));
        } else if let Some(h) = t.strip_prefix("## ") {
            html.push_str(&format!("<h2 id=\"{}\">{}</h2>", slug(h), esc(h)));
        } else if let Some(h) = t.strip_prefix("# ") {
            html.push_str(&format!("<h1 id=\"{}\">{}</h1>", slug(h), esc(h)));
        } else if t.is_empty() {
        } else {
            html.push_str(&format!("<p>{}</p>", esc(t)));
        }
    }
    if in_code || in_mermaid { html.push_str("</pre>"); }
    html
}

fn render_output(c: &Cell) -> String {
    let mut h = String::new();
    if !c.out.is_empty() {
        if c.out.contains("<svg") || c.out.contains("<!--rubook-html:start-->") {
            let body = c.out.replace("<!--rubook-html:start-->", "")
                .replace("<!--rubook-html:end-->", "");
            h.push_str(&format!("<div class=\"out\">{body}</div>"));
        } else {
            h.push_str(&format!("<div class=\"out\"><pre>{}</pre></div>", esc(&c.out)));
        }
    }
    if !c.err.is_empty() {
        h.push_str(&format!("<div class=\"out err\"><pre>{}</pre></div>", esc(&c.err)));
    }
    h
}


fn render_browse(dir: &str) -> String {
    let mut entries: Vec<(bool, String)> = vec![];
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') { continue; }
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir || name.ends_with(".ipynb") {
                entries.push((is_dir, name));
            }
        }
    }
    entries.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let base = dir.trim_end_matches('/');
    let mut items = String::new();
    if let Some(parent) = std::path::Path::new(base).parent() {
        items.push_str(&format!(
            "<li>📁 <a href=\"/browse?dir={}\">..（上層）</a></li>",
            esc(&parent.to_string_lossy())));
    }
    for (is_dir, name) in &entries {
        let full = format!("{base}/{name}");
        if *is_dir {
            items.push_str(&format!(
                "<li>📁 <a href=\"/browse?dir={}\">{}/</a></li>", esc(&full), esc(name)));
        } else {
            items.push_str(&format!(
                "<li>📓 <a href=\"/open?path={}\">{}</a></li>", esc(&full), esc(name)));
        }
    }
    if entries.is_empty() {
        items.push_str("<li>（這個資料夾沒有 .ipynb）</li>");
    }
    format!(r#"<!DOCTYPE html>
<html lang="zh-Hant"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>rubook — {}</title><style>{CSS}</style></head><body>
<div class="nb-layout"><div class="nb-wrap">
<div class="nb-toolbar"><strong>rubook</strong><span>{}</span></div>
<ul class="browse-list">{}</ul>
</div></div></body></html>"#, esc(dir), esc(dir), items)
}

fn render_page(st: &State, msg: &str) -> String {
    let mut cells = String::new();
    for c in &st.doc.cells {
        let head = format!(
            "<div class=\"cell-head\"><span class=\"kind\">{}{}</span>{}\
             <button type=\"button\" class=\"ghost\" onclick=\"foldCell({})\">▾</button>{}\
             <button name=\"action\" value=\"up:{}\" class=\"ghost\">↑</button>\
             <button name=\"action\" value=\"down:{}\" class=\"ghost\">↓</button>\
             <button name=\"action\" value=\"addcode:{}\" class=\"ghost\">+ Code</button>\
             <button name=\"action\" value=\"addmd:{}\" class=\"ghost\">+ Markdown</button>\
             <button name=\"action\" value=\"del:{}\" class=\"ghost\">✕</button></div>",
            if c.kind == "code" { "" } else { "Markdown" },
            c.count.map(|n| format!(" [{n}]")).unwrap_or_default()
                + &c.ms.map(|ms| format!(" {ms}ms {}", if c.err.is_empty() { "✓" } else { "✗" })).unwrap_or_default(),
            if c.kind == "code" {
                let opts = ["lean", "python", "rust", "javascript", "lee"].iter().map(|l| {
                    format!("<option value=\"{l}\"{}>{l}</option>",
                            if *l == c.lang { " selected" } else { "" })
                }).collect::<String>();
                format!("<select name=\"lang_{}\" title=\"cell 語言（可混合）\">{opts}</select>", c.id)
            } else { String::new() },
            c.id,
            if c.kind == "code" {
                format!("<button name=\"action\" value=\"run:{}\">▶ 執行</button>\
                         <button type=\"button\" class=\"ghost\" onclick=\"toggleExplain({})\">解說</button>",
                        c.id, c.id)
            } else {
                format!("<button type=\"button\" class=\"ghost\" onclick=\"toggleEdit({})\">編輯/預覽</button>\
                         <button name=\"action\" value=\"preview\" class=\"ghost\">更新預覽</button>", c.id)
            },
            c.id, c.id, c.id, c.id, c.id);
        let rows = c.source.lines().count() + 2;
        let body = if c.kind == "code" {
            format!("<textarea class=\"code\" id=\"src-{}\" name=\"src_{}\" rows=\"{}\" spellcheck=\"false\">{}</textarea>\
                     <div class=\"cell-explain\" id=\"explain-{}\" style=\"display:none\"></div>",
                    c.id, c.id, rows.max(3), esc(&c.source), c.id)
        } else {
            format!("<div class=\"preview\" id=\"pv-{}\" ondblclick=\"toggleEdit({})\">{}</div>\
                     <textarea id=\"src-{}\" name=\"src_{}\" rows=\"{}\" style=\"display:none\" spellcheck=\"false\">{}</textarea>",
                    c.id, c.id, render_markdown(&c.source), c.id, c.id, rows.max(3), esc(&c.source))
        };
        cells.push_str(&format!(
            "<section class=\"cell\" id=\"cell-{}\">{}<div class=\"cell-body\" id=\"body-{}\">{}{}</div></section>",
            c.id, head, c.id, body, render_output(c)));
    }
    format!(r#"<!DOCTYPE html>
<html lang="zh-Hant"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>rubook</title>
<link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/katex@0.16.11/dist/katex.min.css">
<script defer src="https://cdn.jsdelivr.net/npm/katex@0.16.11/dist/katex.min.js"></script>
<script defer src="https://cdn.jsdelivr.net/npm/katex@0.16.11/dist/contrib/auto-render.min.js"></script>
<script defer src="https://cdn.jsdelivr.net/npm/mermaid@10.9.3/dist/mermaid.min.js"></script>
<style>{CSS}</style></head><body>
<form method="post" action="/"><div class="nb-layout"><div class="nb-wrap">
<div class="nb-toolbar"><strong>rubook</strong>
{}
<button name="action" value="runall">▶▶ 全部執行</button>
<button type="button" class="ghost" onclick="fetch('/api/interrupt',{{method:'POST'}})">■ 停止</button>
<button name="action" value="addcode:0" class="ghost">+ Code</button>
<button name="action" value="addmd:0" class="ghost">+ Markdown</button>
<input type="search" id="nb-search" placeholder="搜尋 cell…" oninput="nbSearch(this.value)" style="max-width:10em">
<span class="sp"></span>
<span class="menu-wrap"><button type="button" class="ghost" onclick="toggleMenu(event)">☰ 功能表</button>
<span class="menu-pop" id="menu-pop" style="display:none">
<input type="text" name="path" value="{}" placeholder="檔案路徑 .ipynb">
<button name="action" value="save" class="ghost">儲存</button>
<button name="action" value="open" class="ghost">開啟</button>
<a class="nb-btn ghost" href="/export.ipynb">匯出 .ipynb</a>
<a class="nb-btn ghost" href="/export.html">匯出 HTML</a>
<button name="action" value="clear" class="ghost">清除輸出</button>
<button name="action" value="restart" class="ghost">重啟 kernel</button>
<a class="nb-btn ghost" href="/template/python">範本 Python</a>
<a class="nb-btn ghost" href="/template/lean">範本 Lean</a>
<a class="nb-btn ghost" href="/template/live">範本 live canvas</a>
</span></span></div>
<div id="nb-main">{}{}</div>
</div></div></form>
<script>{JS}</script></body></html>"#,
        if st.browse.is_some() {
            "<a class=\"nb-btn\" href=\"/browse\" style=\"text-decoration:none\">目錄</a>"
        } else { "" },
        esc(&st.path),
        if msg.is_empty() { String::new() } else { format!("<div class=\"msg\">{}</div>", esc(msg)) },
        cells)
}

/// 作者標註彙整（--@ / #@ / //@，行尾或上一行），與前端整段解說同一規則
fn explain_notes(source: &str) -> Vec<String> {
    let lines: Vec<&str> = source.lines().collect();
    let mut notes: Vec<String> = vec![];
    for (idx, line) in lines.iter().enumerate() {
        let mut note = String::new();
        for marker in ["--@", "#@", "//@"] {
            if let Some(pos) = line.find(marker) {
                if !line.trim_start().starts_with(marker) {
                    note = line[pos + marker.len()..].trim().to_string();
                }
                break;
            }
        }
        if note.is_empty() && idx > 0 {
            let prev = lines[idx - 1].trim();
            for marker in ["--@", "#@", "//@"] {
                if let Some(rest) = prev.strip_prefix(marker) {
                    note = rest.trim().to_string();
                    break;
                }
            }
        }
        if !note.is_empty() && notes.last() != Some(&note) {
            notes.push(note);
        }
    }
    notes
}

/// 匯出靜態 HTML：單檔、唯讀，四語言 cell 與輸出、Mermaid/KaTeX（CDN）
fn export_html(st: &State) -> String {
    let title = std::path::Path::new(&st.path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("rubook")
        .to_string();
    // 目錄：markdown 標題（# 與 ##）錨點
    let mut toc = String::new();
    for c in &st.doc.cells {
        if c.kind != "markdown" {
            continue;
        }
        for line in c.source.lines() {
            let t = line.trim();
            let (lvl, h) = if let Some(h) = t.strip_prefix("## ") {
                (2, h)
            } else if let Some(h) = t.strip_prefix("# ") {
                (1, h)
            } else {
                continue;
            };
            toc.push_str(&format!(
                "<li style=\"margin-left:{}em\"><a href=\"#{}\">{}</a></li>",
                (lvl - 1) as f32 * 1.2,
                slug(h),
                esc(h)
            ));
        }
    }
    let toc = if toc.is_empty() {
        String::new()
    } else {
        format!("<nav class=\"toc\"><h4>目錄</h4><ul>{toc}</ul></nav>")
    };
    let mut cells = String::new();
    for c in &st.doc.cells {
        if c.kind == "code" {
            cells.push_str(&format!(
                "<section class=\"cell\"><div class=\"cell-head\"><span class=\"kind\">{}{}</span></div>\
                 <div class=\"cell-body\"><pre class=\"code\">{}</pre>{}</div></section>",
                esc(&c.lang),
                c.count.map(|n| format!(" [{n}]")).unwrap_or_default()
                + &c.ms.map(|ms| format!(" {ms}ms {}", if c.err.is_empty() { "✓" } else { "✗" })).unwrap_or_default(),
                esc(&c.source),
                {
                    let notes = explain_notes(&c.source);
                    let explain = if notes.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "<div class=\"cell-explain\"><h4>整段解說</h4><ul>{}</ul></div>",
                            notes.iter().map(|n| format!("<li>{}</li>", esc(n))).collect::<String>()
                        )
                    };
                    format!("{explain}{}", render_output(c))
                }
            ));
        } else {
            cells.push_str(&format!(
                "<section class=\"cell\"><div class=\"cell-body\"><div class=\"preview\">{}</div></div></section>",
                render_markdown(&c.source)
            ));
        }
    }
    format!(
        r#"<!DOCTYPE html>
<html lang="zh-Hant"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{}</title>
<link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/katex@0.16.11/dist/katex.min.css">
<script defer src="https://cdn.jsdelivr.net/npm/katex@0.16.11/dist/katex.min.js"></script>
<script defer src="https://cdn.jsdelivr.net/npm/katex@0.16.11/dist/contrib/auto-render.min.js" onload="renderMathInElement(document.body)"></script>
<script defer src="https://cdn.jsdelivr.net/npm/mermaid@10.9.3/dist/mermaid.min.js" onload="mermaid.initialize({{startOnLoad:true,securityLevel:'strict'}})"></script>
<style>{CSS}
pre.code{{white-space:pre-wrap;overflow-x:auto}}</style></head><body>
<div class="nb-layout"><div class="nb-wrap">{toc}<div id="nb-main">{}</div>
<p style="color:#888;font-size:.85em">由 rubook 匯出</p>
</div></div></body></html>"#,
        esc(&title),
        cells
    )
}

const CSS: &str = include_str!("rubook.css");
const JS: &str = include_str!("rubook.js");

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => { out.push(b' '); i += 1; }
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                out.push(u8::from_str_radix(hex, 16).unwrap_or(b'%'));
                i += 3;
            }
            b => { out.push(b); i += 1; }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_form(body: &str) -> HashMap<String, String> {
    body.split('&').filter_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        Some((url_decode(k), url_decode(v)))
    }).collect()
}

fn handle_post(st: &mut State, form: &HashMap<String, String>) -> String {
    // 同步 cell 原始碼
    for c in st.doc.cells.iter_mut() {
        if let Some(src) = form.get(&format!("src_{}", c.id)) {
            c.source = src.clone();
        }
    }
    for c in st.doc.cells.iter_mut() {
        if let Some(lang) = form.get(&format!("lang_{}", c.id)) {
            c.lang = lang.clone();
        }
    }
    let action = form.get("action").cloned().unwrap_or_default();
    let (cmd, arg) = match action.split_once(':') {
        Some((c, a)) => (c.to_string(), a.parse::<u64>().unwrap_or(0)),
        None => (action.clone(), 0),
    };
    let idx_of = |st: &State, id: u64| st.doc.cells.iter().position(|c| c.id == id);
    match cmd.as_str() {
        "run" => {
            if let Some(idx) = idx_of(st, arg) {
                let t = Instant::now();
                let (out, err) = exec_cell(st, idx);
                st.doc.exec_count += 1;
                let n = st.doc.exec_count;
                st.doc.cells[idx].out = out;
                st.doc.cells[idx].err = err;
                st.doc.cells[idx].count = Some(n);
                st.doc.cells[idx].ms = Some(t.elapsed().as_millis() as u64);
                return format!("執行完成（{} ms）", t.elapsed().as_millis());
            }
        }
        "runall" => {
            let t = Instant::now();
            for idx in 0..st.doc.cells.len() {
                if st.doc.cells[idx].kind != "code" { continue; }
                let tc = Instant::now();
                let (out, err) = exec_cell(st, idx);
                st.doc.cells[idx].ms = Some(tc.elapsed().as_millis() as u64);
                st.doc.exec_count += 1;
                let n = st.doc.exec_count;
                st.doc.cells[idx].out = out;
                st.doc.cells[idx].err = err;
                st.doc.cells[idx].count = Some(n);
            }
            return format!("全部執行完成（{} ms）", t.elapsed().as_millis());
        }
        "addcode" | "addmd" => {
            let id = st.doc.next_id;
            st.doc.next_id += 1;
            let cell = Cell {
                id,
                kind: if cmd == "addcode" { "code".into() } else { "markdown".into() },
                lang: st.doc.cells.iter().rev()
                    .find(|c| c.kind == "code")
                    .map(|c| c.lang.clone())
                    .unwrap_or_else(|| "python".into()),
                source: if cmd == "addcode" { String::new() } else { "## 新章節".into() },
                out: "".into(), err: "".into(), count: None, ms: None,
            };
            match idx_of(st, arg) {
                Some(i) => st.doc.cells.insert(i + 1, cell),
                None => st.doc.cells.push(cell),
            }
        }
        "del" => {
            if let Some(i) = idx_of(st, arg) { st.doc.cells.remove(i); }
        }
        "up" => {
            if let Some(i) = idx_of(st, arg) {
                if i > 0 { st.doc.cells.swap(i, i - 1); }
            }
        }
        "down" => {
            if let Some(i) = idx_of(st, arg) {
                if i + 1 < st.doc.cells.len() { st.doc.cells.swap(i, i + 1); }
            }
        }
        "clear" => {
            for c in st.doc.cells.iter_mut() {
                c.out.clear(); c.err.clear(); c.count = None;
            }
        }
        "restart" => {
            for (_, mut r) in st.repls.drain() { let _ = r.child.kill(); }
            return "kernel 已重啟".into();
        }
        "autosave" => {
            // 自動儲存：只存已開啟的 .ipynb，寫入前備份 .bak
            if st.path.ends_with(".ipynb") {
                let _ = std::fs::copy(&st.path, format!("{}.bak", st.path));
                let text = serde_json::to_string_pretty(&doc_to_ipynb(&st.doc)).unwrap();
                let _ = std::fs::write(&st.path, text);
            }
            return String::new();
        }
        "save" => {
            let path = form.get("path").cloned().unwrap_or_default();
            if path.is_empty() { return "請先填檔案路徑".into(); }
            let text = serde_json::to_string_pretty(&doc_to_ipynb(&st.doc)).unwrap();
            match std::fs::write(&path, text) {
                Ok(_) => { st.path = path.clone(); return format!("已儲存 {path}"); }
                Err(e) => return format!("儲存失敗：{e}"),
            }
        }
        "open" => {
            let path = form.get("path").cloned().unwrap_or_default();
            if std::path::Path::new(&path).is_dir() {
                st.browse = Some(path.clone());
                return format!("瀏覽資料夾 {path}（點目錄連結）");
            }
            match std::fs::read_to_string(&path) {
                Ok(text) => match serde_json::from_str::<Value>(&text) {
                    Ok(v) => {
                        st.doc = doc_from_ipynb(&v);
                        st.path = path.clone();
                        for (_, mut r) in st.repls.drain() { let _ = r.child.kill(); }
                        return format!("已開啟 {path}");
                    }
                    Err(e) => return format!("ipynb 解析失敗：{e}"),
                },
                Err(e) => return format!("開啟失敗：{e}"),
            }
        }
        _ => {}
    }
    String::new()
}

static RUBOOK_PORT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(8766);

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut port = 8766u16;
    let mut host = "127.0.0.1".to_string();
    let mut file: Option<String> = None;
    let mut lang = "lean".to_string();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--port" => { i += 1; port = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(8766); }
            "--host" => { i += 1; host = args.get(i).cloned().unwrap_or(host); }
            "--file" => { i += 1; file = args.get(i).cloned(); }
            "--lang" => { i += 1; lang = args.get(i).cloned().unwrap_or(lang); }
            "--help" | "-h" => {
                println!("rubook — 多語言 ipynb 執行環境（Lean/Python/Rust/JavaScript）\n\
                          用法：rubook [--host 127.0.0.1] [--port 8766] [--file notebook.ipynb|資料夾] [--lang lean|python|rust|javascript|lee]\n\
                          安裝：rupm install rust:ccc-claude-opus/rubook --bin");
                return;
            }
            other => eprintln!("未知參數：{other}"),
        }
        i += 1;
    }
    let mut browse: Option<String> = None;
    let (doc, path) = match &file {
        Some(p) if std::path::Path::new(p).is_dir() => {
            browse = Some(p.clone());
            (demo_doc(&lang), p.clone())
        }
        Some(p) => match std::fs::read_to_string(p) {
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(v) => (doc_from_ipynb(&v), p.clone()),
                Err(e) => { eprintln!("ipynb 解析失敗：{e}"); (demo_doc(&lang), p.clone()) }
            },
            Err(_) => (demo_doc(&lang), p.clone()),
        },
        None => (demo_doc(&lang), String::new()),
    };
    RUBOOK_PORT.store(port, std::sync::atomic::Ordering::Relaxed);
    let state = Arc::new(Mutex::new(State { doc, path, repls: HashMap::new(), browse }));
    let listener = TcpListener::bind((host.as_str(), port)).expect("bind failed");
    println!("rubook: http://{host}:{port}/");
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let state = state.clone();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut req_line = String::new();
            if reader.read_line(&mut req_line).is_err() { return; }
            let mut parts = req_line.split_whitespace();
            let method = parts.next().unwrap_or("").to_string();
            let path = parts.next().unwrap_or("/").to_string();
            let mut content_length = 0usize;
            let mut ws_key = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() { return; }
                if line == "\r\n" || line.is_empty() { break; }
                if let Some((k, v)) = line.split_once(':') {
                    if k.trim().eq_ignore_ascii_case("content-length") {
                        content_length = v.trim().parse().unwrap_or(0);
                    }
                    if k.trim().eq_ignore_ascii_case("sec-websocket-key") {
                        ws_key = v.trim().to_string();
                    }
                }
            }
            if path == "/health" {
                let _ = write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok");
                return;
            }
            if path == "/ws" && !ws_key.is_empty() {
                ws_handle(stream, &mut reader, &ws_key);
                return;
            }
            if path.starts_with("/api/event") {
                let wait: u64 = path.split("wait=").nth(1).and_then(|v| v.parse().ok()).unwrap_or(0);
                let mut resp = String::new();
                for _ in 0..=wait * 10 {
                    if let Some(ev) = ws_events().lock().unwrap().pop_front() {
                        resp = ev;
                        break;
                    }
                    if wait == 0 { break; }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                let _ = write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", resp.len(), resp);
                return;
            }
            if method == "POST" && path == "/api/interrupt" {
                let hit = interrupt_running();
                let resp = if hit { "已中斷" } else { "沒有執行中的 cell" };
                let _ = write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: text/plain; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", resp.len(), resp);
                return;
            }
            let mut body = vec![0u8; content_length];
            let _ = reader.read_exact(&mut body);
            let body = String::from_utf8_lossy(&body).into_owned();
            let (status, ctype, resp) = {
                let mut st = state.lock().unwrap();
                if method == "POST" && path == "/api/action" {
                    let form = parse_form(&body);
                    let msg = handle_post(&mut st, &form);
                    let html = render_page(&st, &msg);
                    ("200 OK", "application/json",
                     serde_json::to_string(&json!({"html": html})).unwrap())
                } else if method == "POST" {
                    let form = parse_form(&body);
                    let msg = handle_post(&mut st, &form);
                    ("200 OK", "text/html; charset=utf-8", render_page(&st, &msg))
                } else if path.starts_with("/browse") {
                    let dir = path.split("dir=").nth(1)
                        .map(|d| url_decode(d))
                        .or_else(|| st.browse.clone())
                        .unwrap_or_else(|| ".".into());
                    st.browse = Some(dir.clone());
                    ("200 OK", "text/html; charset=utf-8", render_browse(&dir))
                } else if path.starts_with("/open") {
                    let target = path.split("path=").nth(1)
                        .map(|d| url_decode(d)).unwrap_or_default();
                    let msg = match std::fs::read_to_string(&target) {
                        Ok(text) => match serde_json::from_str::<Value>(&text) {
                            Ok(v) => {
                                st.doc = doc_from_ipynb(&v);
                                st.path = target.clone();
                                for (_, mut r) in st.repls.drain() { let _ = r.child.kill(); }
                                format!("已開啟 {target}")
                            }
                            Err(e) => format!("ipynb 解析失敗：{e}"),
                        },
                        Err(e) => format!("開啟失敗：{e}"),
                    };
                    ("200 OK", "text/html; charset=utf-8", render_page(&st, &msg))
                } else if let Some(tpl) = path.strip_prefix("/template/") {
                    st.doc = demo_doc(tpl);
                    st.path = String::new();
                    ("200 OK", "text/html; charset=utf-8", render_page(&st, "已載入範本（未儲存）"))
                } else if path == "/export.ipynb" {
                    ("200 OK", "application/json",
                     serde_json::to_string_pretty(&doc_to_ipynb(&st.doc)).unwrap())
                } else if path == "/export.html" {
                    ("200 OK", "text/html; charset=utf-8", export_html(&st))
                } else if path == "/healthz" {
                    ("200 OK", "text/plain", "ok".into())
                } else if path == "/" && st.browse.is_some()
                    && std::path::Path::new(&st.path).is_dir() {
                    let dir = st.browse.clone().unwrap();
                    ("200 OK", "text/html; charset=utf-8", render_browse(&dir))
                } else {
                    ("200 OK", "text/html; charset=utf-8", render_page(&st, ""))
                }
            };
            let _ = write!(stream,
                "HTTP/1.1 {status}\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                resp.len(), resp);
        });
    }
}
