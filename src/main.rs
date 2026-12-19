//! rubook：多語言 ipynb 執行環境（Lean / Python / Rust / JavaScript）
//! Rust 單一執行檔起本機 HTTP server，kernel 為子行程。
//! 安裝一律 rupm：`rupm install rust:ccc-claude-opus/rubook`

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
    lang: String, // lean | python | rust | javascript（per-cell，可混合）
    source: String,
    out: String,
    err: String,
    count: Option<u64>,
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
        "rust" => ("# rubook Rust 範例".into(),
            "//@ 定義平方函數\nfn square(x: i64) -> i64 { x * x }\n//@ 印出結果\nprintln!(\"{}\", square(7));".into()),
        _ => ("# rubook Lean 範例".into(),
            "--@ 定義平方函數\ndef square (x : Nat) : Nat := x * x\n--@ 計算結果\n#eval square 7".into()),
    };
    Doc {
        lang: lang.into(),
        cells: vec![
            Cell { id: 1, kind: "markdown".into(), lang: lang.into(), source: md, out: "".into(), err: "".into(), count: None },
            Cell { id: 2, kind: "code".into(), lang: lang.into(), source: code, out: "".into(), err: "".into(), count: None },
        ],
        next_id: 3,
        exec_count: 0,
    }
}

// ---------- ipynb ----------
fn doc_to_ipynb(doc: &Doc) -> Value {
    let cells: Vec<Value> = doc.cells.iter().map(|c| {
        let mut outputs = vec![];
        if !c.out.is_empty() {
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
                    else { out.push_str(&text); }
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
            });
            id += 1;
        }
    }
    Doc { lang, cells, next_id: id, exec_count: 0 }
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
import sys, io, contextlib, traceback
g = {}
while True:
    line = sys.stdin.readline()
    if not line: break
    n = int(line.strip())
    src = sys.stdin.read(n)
    out, err = io.StringIO(), io.StringIO()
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
const ctx = vm.createContext({console});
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
    try { vm.runInContext(src, ctx); }
    catch (e) { err = String(e && e.stack || e); }
    process.stdout.write('\x00ERR\x00' + err + '\x00END\x00\n');
  }
});
"#),
        _ => return None,
    };
    let args: Vec<&str> = if lang == "python" { vec!["-u", "-c", script] }
        else { vec!["-e", script] };
    let mut child = Command::new(cmd)
        .args(&args)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().ok()?;
    let stdin = child.stdin.take()?;
    let stdout = BufReader::new(child.stdout.take()?);
    Some(Repl { child, stdin, stdout })
}

impl Repl {
    fn exec(&mut self, src: &str) -> (String, String) {
        let _ = write!(self.stdin, "{}\n{}", src.chars().count(), src);
        let _ = self.stdin.flush();
        let mut out = String::new();
        let mut line = String::new();
        loop {
            line.clear();
            match self.stdout.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    out.push_str(&line);
                    if out.contains("\x00END\x00") { break; }
                }
            }
        }
        let out = out.replace("\x00END\x00\n", "").replace("\x00END\x00", "");
        match out.split_once("\x00ERR\x00") {
            Some((o, e)) => (o.to_string(), e.to_string()),
            None => (out, String::new()),
        }
    }
}

fn run_cmd(cmd: &str, args: &[&str], envs: &[(String, String)]) -> (String, String) {
    match Command::new(cmd).args(args).envs(envs.iter().cloned()).output() {
        Ok(o) => (String::from_utf8_lossy(&o.stdout).into_owned(),
                  String::from_utf8_lossy(&o.stderr).into_owned()),
        Err(e) => (String::new(), format!("{cmd}: {e}")),
    }
}

/// Lean：累積前綴重跑，import hoist，LEAN_PATH 含 rupm 全域註冊
fn exec_lean(cells: &[Cell], upto: usize) -> (String, String) {
    let mut imports: Vec<String> = vec![];
    let mut body = String::new();
    for c in cells.iter().take(upto + 1) {
        if c.kind != "code" || c.lang != "lean" || c.source.starts_with("-- rubook: noexec") { continue; }
        for line in c.source.lines() {
            let t = line.trim();
            if t.starts_with("import ") {
                let m = t.trim_start_matches("import ").trim().to_string();
                if !imports.contains(&m) { imports.push(m); }
                body.push('\n');
            } else {
                body.push_str(line);
                body.push('\n');
            }
        }
        body.push_str("%%RUBOOK_CELL%%\n");
    }
    let mut src = String::new();
    for m in &imports { src.push_str(&format!("import {m}\n")); }
    // marker 換成 #eval 印標記，藉此只取最後一格輸出
    let body = body.replace("%%RUBOOK_CELL%%", "#eval IO.println \"%%RUBOOK_CELL%%\"");
    src.push_str(&body);
    if !src.contains("def main") {
        src.push_str("\ndef main : IO Unit := pure ()\n");
    }
    let dir = std::env::temp_dir().join("rubook-lean");
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("cell.lean");
    let _ = std::fs::write(&file, &src);
    // rupm 全域註冊 LEAN_PATH
    let mut lean_path = String::new();
    if !imports.is_empty() {
        let (out, _) = run_cmd("rupm", &["lean-path"], &[]);
        let _ = out;
        let args: Vec<&str> = std::iter::once("lean-path")
            .chain(imports.iter().map(|s| s.as_str())).collect();
        let (out, _) = run_cmd("rupm", &args, &[]);
        lean_path = out.trim().to_string();
    }
    let mut envs = vec![];
    if !lean_path.is_empty() {
        let old = std::env::var("LEAN_PATH").unwrap_or_default();
        envs.push(("LEAN_PATH".into(),
            if old.is_empty() { lean_path } else { format!("{lean_path}:{old}") }));
    }
    let (out, err) = run_cmd("lean", &["--run", file.to_str().unwrap()], &envs);
    let out = out.rsplit("%%RUBOOK_CELL%%\n").nth(1)
        .map(|s| s.to_string())
        .unwrap_or_else(|| out.replace("%%RUBOOK_CELL%%\n", ""));
    (out, err)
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
            let t = chunk.trim_start();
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
        if ["lean","python","rust","javascript"].contains(&m) {
            st.doc.cells[idx].lang = m.to_string();
        }
    }
    let lang = st.doc.cells[idx].lang.clone();
    match lang.as_str() {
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
        _ => exec_lean(&st.doc.cells, idx),
    }
}

// ---------- HTTP ----------
fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
        .replace('"', "&quot;")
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
            html.push_str(&format!("<h3>{}</h3>", esc(h)));
        } else if let Some(h) = t.strip_prefix("## ") {
            html.push_str(&format!("<h2>{}</h2>", esc(h)));
        } else if let Some(h) = t.strip_prefix("# ") {
            html.push_str(&format!("<h1>{}</h1>", esc(h)));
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
            c.count.map(|n| format!(" [{n}]")).unwrap_or_default(),
            if c.kind == "code" {
                let opts = ["lean", "python", "rust", "javascript"].iter().map(|l| {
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
<button name="action" value="addcode:0" class="ghost">+ Code</button>
<button name="action" value="addmd:0" class="ghost">+ Markdown</button>
<span class="sp"></span>
<span class="menu-wrap"><button type="button" class="ghost" onclick="toggleMenu(event)">☰ 功能表</button>
<span class="menu-pop" id="menu-pop" style="display:none">
<input type="text" name="path" value="{}" placeholder="檔案路徑 .ipynb">
<button name="action" value="save" class="ghost">儲存</button>
<button name="action" value="open" class="ghost">開啟</button>
<a class="nb-btn ghost" href="/export.ipynb">匯出 .ipynb</a>
<button name="action" value="clear" class="ghost">清除輸出</button>
<button name="action" value="restart" class="ghost">重啟 kernel</button>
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
                return format!("執行完成（{} ms）", t.elapsed().as_millis());
            }
        }
        "runall" => {
            let t = Instant::now();
            for idx in 0..st.doc.cells.len() {
                if st.doc.cells[idx].kind != "code" { continue; }
                let (out, err) = exec_cell(st, idx);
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
                out: "".into(), err: "".into(), count: None,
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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut port = 8766u16;
    let mut file: Option<String> = None;
    let mut lang = "lean".to_string();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--port" => { i += 1; port = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(8766); }
            "--file" => { i += 1; file = args.get(i).cloned(); }
            "--lang" => { i += 1; lang = args.get(i).cloned().unwrap_or(lang); }
            "--help" | "-h" => {
                println!("rubook — 多語言 ipynb 執行環境（Lean/Python/Rust/JavaScript）\n\
                          用法：rubook [--port 8766] [--file notebook.ipynb|資料夾] [--lang lean|python|rust|javascript]\n\
                          安裝：rupm install rust:ccc-claude-opus/rubook");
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
    let state = Arc::new(Mutex::new(State { doc, path, repls: HashMap::new(), browse }));
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("bind failed");
    println!("rubook: http://127.0.0.1:{port}/");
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
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() { return; }
                if line == "\r\n" || line.is_empty() { break; }
                if let Some((k, v)) = line.split_once(':') {
                    if k.trim().eq_ignore_ascii_case("content-length") {
                        content_length = v.trim().parse().unwrap_or(0);
                    }
                }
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
                } else if path == "/export.ipynb" {
                    ("200 OK", "application/json",
                     serde_json::to_string_pretty(&doc_to_ipynb(&st.doc)).unwrap())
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
