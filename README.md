# rubook

多語言 ipynb 執行環境：Lean / Python / Rust / JavaScript。
leanbook 的通用版，Rust 寫伺服器，rucloud / Cloudflare Worker 版在 `site/`。

## 安裝（一律 rupm）

```bash
rupm install rust:ccc-claude-opus/rubook
rubook --lang python        # http://127.0.0.1:8766/
rubook --file examples/lean.ipynb
```

Lean 模組全域註冊後任何目錄可 import：

```bash
rupm install lean:leanai --lib RStat,RPlot
```

## kernel

- Python / JavaScript：常駐子行程，狀態保留
- Lean：累積前綴重跑，import hoist，LEAN_PATH 含 rupm 全域註冊
- Rust：累積 cell，頂層項目在外、敘述包進 main，rustc 編譯執行

點程式碼區塊顯示整段解說（`--@` / `#@` / `//@` 作者標註彙整）。

## Worker 展示站

```bash
cd site && rucloud dev .     # 或 npx wrangler dev
rucloud deploy .             # 或 npx wrangler deploy
```

Worker 無法 spawn kernel 行程，執行一律在本機 rubook；展示站提供說明與安裝指令。

設計見 `doc/roadmap.md`。
