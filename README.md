# rubook

多語言 ipynb 執行環境：Lean / Python / Rust / JavaScript / Lee。
leanbook 的通用版，Rust 寫伺服器，rucloud / Cloudflare Worker 版在 `site/`。

## 安裝（一律 rupm）

```bash
rupm install rust:ccc-claude-opus/rubook --bin
rubook --file examples      # 目錄頁點選檔案，http://127.0.0.1:8766/
rubook --file examples/mixed.ipynb
```

Lean 模組全域註冊後任何目錄可 import：

```bash
rupm install lean:leanai --lib RStat,RPlot
```

## kernel

- Python / JavaScript：常駐子行程，狀態保留
- Lean：前綴 cell 編成 olean 快取（改了才重編），只跑最後一格，import hoist，LEAN_PATH 含 rupm 全域註冊
- Rust：累積 cell，頂層項目在外、敘述包進 main，rustc 編譯執行
- Lee：累積 cell 成一個檔案，`lee run`（VM 執行，`#eval` 與 `main` 都會跑）；套件用 rupm `lee:` 生態或 `lee add`

點程式碼區塊顯示整段解說（`--@` / `#@` / `//@` 作者標註彙整）。

live canvas：cell 輸出 canvas 後，Python `rubook_live(obj)` / JavaScript `rubookLive(obj)` 經 WebSocket 即時推 frame，前端 `rubookLive('cv', (ctx, d, cv) => {...})` 繪製（範例 `examples/live.ipynb`；Lean/Rust 印 `RUBOOK_LIVE:<json>` 行轉發，執行完送出）。雙向：前端 `rubookSend('cv', obj)` 送事件，cell 用 `rubook_event()`（Python）/ `await rubookEvent()`（JavaScript）接收。

工具列「■ 停止」中斷執行中的 cell；Python 輸出即時串流；編輯後自動儲存（.bak 備份）；工具列搜尋跳 cell；HTML/SVG 輸出與 Jupyter display_data 互通。每格顯示執行時間與 ✓/✗；`rubook_slider` 參數滑桿、`rubook_table`/`rubook_plot` 輔助（Python）；Shift+Enter 執行、Ctrl+S 儲存、Tab 縮排；編輯後後續 cell 標記 stale；功能表範本；列印 CSS。

功能表可匯出 `.ipynb` 或靜態 HTML（單檔唯讀、五語言 cell 與輸出、Mermaid/KaTeX CDN，分享不用跑 server）。

## Worker 展示站

```bash
cd site && rucloud dev .     # 或 npx wrangler dev
rucloud deploy .             # 或 npx wrangler deploy
```

Worker 無法 spawn kernel 行程，執行一律在本機 rubook；展示站提供說明與安裝指令。

設計見 `doc/roadmap.md`。
