// rubook 展示站：同一 wrangler 專案可部署到 rucloud 或 Cloudflare。
// 執行需要本機 rubook（Worker 無法 spawn kernel 行程）。
const html = `<!DOCTYPE html>
<html lang="zh-Hant"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>rubook — 多語言 ipynb 執行環境</title>
<style>body{font-family:system-ui,sans-serif;max-width:760px;margin:40px auto;padding:0 20px;line-height:1.7}
code{background:#f3f4f6;padding:2px 6px;border-radius:4px}pre{background:#111827;color:#e5e7eb;padding:16px;border-radius:8px;overflow:auto}</style>
</head><body>
<h1>rubook</h1>
<p>多語言 ipynb 執行環境：Lean / Python / Rust / JavaScript，leanbook 的通用版。
Rust 寫本機伺服器與 kernel 管理，這個站是 rucloud / Cloudflare Worker 版前端。</p>
<h2>安裝（一律 rupm）</h2>
<pre>rupm install rust:ccc-claude-opus/rubook --bin
rubook --file examples
# 瀏覽器開 http://127.0.0.1:8766/</pre>
<p>Lean 模組全域註冊：<code>rupm install lean:leanai --lib RStat</code>，
rubook 自動查 <code>rupm lean-path</code>，任何目錄可 import。</p>
</body></html>`;
export default {
  async fetch() {
    return new Response(html, { headers: { "content-type": "text/html; charset=utf-8" } });
  }
};
