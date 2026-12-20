# rubook roadmap

多語言 ipynb 執行環境，leanbook 的通用版：Lean / Python / Rust / JavaScript。

## 架構決策
- D1 本機執行：Rust 單一執行檔 `rubook` 起 HTTP server（127.0.0.1），
  kernel 是子行程。Cloudflare Workers / rucloud 無法 spawn 行程，
  所以 Worker 版（site/，wrangler 專案）是展示站 + 前端，
  執行一律連本機 rubook；同一 wrangler 專案可部署 rucloud 或 Cloudflare。
- D2 安裝一律 rupm：`rupm install rust:ccc-claude-opus/rubook --bin`（GitHub，rupm 2.17 rust --bin）
  或 crates.io 發布後 `rupm install rust:rubook`；Lean 模組用
  `rupm install lean:<pkg> --lib` 全域註冊，rubook 查 `rupm lean-path`。
- D3 kernel 策略：
  - Python：常駐 python3 子行程，globals 保留，marker 協定收輸出。
  - JavaScript：常駐 node 子行程，vm context 保留。
  - Lean：累積 cell 前綴重跑（import hoist + LEAN_PATH 含 rupm 註冊），
    之後接 leanbook --kernel 常駐協定。
  - Rust：累積 cell，頂層項目（fn/struct/use…）放外面、敘述包進 main，
    rustc 編譯執行；之後評估 evcxr。
- D4 文件格式：.ipynb（nbformat 4），cell 語言以 notebook kernel 為主，
  之後支援 per-cell 語言標記（%%python 等 magic）。
- D5 UI 沿用 leanbook 經驗：單欄、popup 功能表、點區塊整段解說
  （--@ / #@ / //@ 作者標註彙整）、HTML/SVG 輸出嵌入、responsive。

## 版本
- v0.1：Rust server + 四語言 kernel + ipynb 開/存 + UI + site/ Worker 展示站
- v0.2：per-cell 語言 magic、live canvas（WebSocket，移植 Leanbook.Live 概念）— live canvas 已實作（/ws 廣播、rubook_live/rubookLive、examples/live.ipynb）
- v0.3：Lean 常駐 kernel、Rust evcxr 評估、匯出 HTML/.md
