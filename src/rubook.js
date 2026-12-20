
function leanbookSaveScroll(submitter){
  try{
    sessionStorage.setItem('leanbook-scroll',window.scrollY);
    var a=document.activeElement;
    if(a&&a.id)sessionStorage.setItem('leanbook-focus',a.id);
    else sessionStorage.removeItem('leanbook-focus');
    if(submitter&&submitter.value)
      sessionStorage.setItem('leanbook-action',submitter.value);
    else sessionStorage.removeItem('leanbook-action');
    var editing=[];
    document.querySelectorAll('textarea[id^=src-]').forEach(function(ta){
      var pv=document.getElementById('pv-'+ta.id.slice(4));
      if(pv&&ta.style.display!=='none')editing.push(ta.id.slice(4));
    });
    sessionStorage.setItem('leanbook-editing',editing.join(','));
  }catch(e){}
}
function leanbookRestoreScroll(){
  try{
    var ed=sessionStorage.getItem('leanbook-editing');
    if(ed){ed.split(',').forEach(function(id){
      if(!id)return;
      var ta=document.getElementById('src-'+id),pv=document.getElementById('pv-'+id);
      if(ta&&pv){ta.style.display='block';pv.style.display='none';}
    });}
    var y=sessionStorage.getItem('leanbook-scroll');
    if(y!==null)window.scrollTo(0,parseFloat(y));
    var fid=sessionStorage.getItem('leanbook-focus'),el=null;
    if(fid)el=document.getElementById(fid);
    if(!el){
      var act=sessionStorage.getItem('leanbook-action');
      if(act)el=document.querySelector(
        'button[name=action][value="'+act.replace(/"/g,'')+'"]');
    }
    if(el&&el.focus)el.focus({preventScroll:true});
  }catch(e){}
}
document.addEventListener('submit',function(e){
  leanbookSaveScroll(e.submitter);
},true);
function toggleEdit(id){
  var ta=document.getElementById('src-'+id),pv=document.getElementById('pv-'+id);
  if(!ta||!pv)return;
  var editing=ta.style.display!=='none';
  ta.style.display=editing?'none':'block';
  pv.style.display=editing?'block':'none';
  if(!editing)ta.focus();
}
function importFile(input){
  var f=input.files[0];if(!f)return;
  var r=new FileReader();
  r.onload=function(){
    document.getElementById('import-data').value=r.result;
    document.getElementById('import-name').value=f.name;
    input.form.requestSubmit(document.getElementById('import-btn'));
  };
  r.readAsText(f);
}
leanbookRestoreScroll();
requestAnimationFrame(leanbookRestoreScroll);
document.addEventListener('DOMContentLoaded',function(){
  if(window.renderMathInElement){
    renderMathInElement(document.body,{delimiters:[
      {left:'\\[',right:'\\]',display:true},
      {left:'\\(',right:'\\)',display:false}],throwOnError:false});
    leanbookRestoreScroll();
  }
});
// Mermaid 渲染（離線或語法錯誤時保留原始碼）
document.addEventListener('DOMContentLoaded',function(){
  if(window.mermaid){
    try{
      mermaid.initialize({startOnLoad:false,securityLevel:'strict'});
      var p=mermaid.run({querySelector:'.mermaid'});
      if(p&&p.catch)p.catch(function(e){console.warn('mermaid',e);});
    }catch(e){console.warn('mermaid',e);}
  }
});
// Unicode 輸入：\名稱 + Tab
var unicodeMap={forall:'∀',exists:'∃',alpha:'α',beta:'β',gamma:'γ',delta:'δ',
epsilon:'ε',theta:'θ',lambda:'λ',mu:'μ',pi:'π',sigma:'σ',tau:'τ',phi:'φ',
omega:'ω',Gamma:'Γ',Delta:'Δ',Lambda:'Λ',Sigma:'Σ',Omega:'Ω',to:'→',
leftarrow:'←',iff:'↔',Rightarrow:'⇒',mapsto:'↦',and:'∧',or:'∨',not:'¬',
in:'∈',notin:'∉',subseteq:'⊆',subset:'⊂',cap:'∩',cup:'∪',emptyset:'∅',
le:'≤',ge:'≥',ne:'≠',approx:'≈',equiv:'≡',vdash:'⊢',bot:'⊥',top:'⊤',
circ:'∘',cdot:'·',times:'×',pm:'±',mid:'∣',langle:'⟨',rangle:'⟩',
sum:'∑',prod:'∏',int:'∫',sqrt:'√',infty:'∞',partial:'∂',nabla:'∇',
oplus:'⊕',otimes:'⊗',ell:'ℓ',N:'ℕ',Z:'ℤ',Q:'ℚ',R:'ℝ',C:'ℂ'};
document.addEventListener('keydown',function(e){
  if(e.key!=='Tab')return;
  var ta=document.activeElement;
  if(!ta||ta.tagName!=='TEXTAREA')return;
  var before=ta.value.substring(0,ta.selectionStart);
  var m=before.match(/\\([A-Za-z]+)$/);
  if(!m||!unicodeMap[m[1]])return;
  e.preventDefault();
  var start=ta.selectionStart-m[0].length;
  ta.setRangeText(unicodeMap[m[1]],start,ta.selectionStart,'end');
  ta.dispatchEvent(new Event('input',{bubbles:true}));
});
// v0.2: 語法高亮 overlay
function escapeHtmlJs(s){
  return s.replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;');
}
function highlightLean(src){
  var re=/(--[^\n]*)|("(?:[^"\\]|\\.)*")|(#\w+)|\b(theorem|lemma|def|example|inductive|structure|class|instance|namespace|end|open|import|variable|axiom|abbrev|where|match|with|fun|let|in|if|then|else|do|return|by|intro|exact|apply|rw|simp|omega|induction|cases|constructor|refine|obtain|have|show|forall|exists|Prop|Type|Sort)\b|\b(\d+(?:\.\d+)?)\b/g;
  return escapeHtmlJs(src).replace(re,function(m,com,str,cmd,kw,num){
    if(com)return '<span class="tok-com">'+m+'</span>';
    if(str)return '<span class="tok-str">'+m+'</span>';
    if(cmd)return '<span class="tok-cmd">'+m+'</span>';
    if(kw)return '<span class="tok-kw">'+m+'</span>';
    if(num)return '<span class="tok-num">'+m+'</span>';
    return m;
  });
}
function syncHighlight(ta){
  var hl=document.getElementById('hl-'+ta.id.replace('src-',''));
  if(!hl)return;
  hl.innerHTML=highlightLean(ta.value)+'\n';
  hl.scrollTop=ta.scrollTop;hl.scrollLeft=ta.scrollLeft;
}
function markDirty(ta){
  var dot=document.getElementById('dirty-'+ta.id.replace('src-',''));
  if(dot)dot.style.display=(ta.value!==ta.defaultValue)?'':'none';
}
function initCells(){
document.querySelectorAll('textarea.code').forEach(function(ta){
  if(ta.dataset.bound)return;ta.dataset.bound='1';
  syncHighlight(ta);
  ta.addEventListener('input',function(){syncHighlight(ta);markDirty(ta);});
  ta.addEventListener('scroll',function(){syncHighlight(ta);});
});
document.querySelectorAll('textarea:not(.code)').forEach(function(ta){
  if(ta.dataset.bound)return;ta.dataset.bound='1';
  ta.addEventListener('input',function(){markDirty(ta);});
});
}
initCells();
// v0.2: Shift+Enter 執行並跳下一 cell；Ctrl/Cmd+Enter 執行本 cell
document.addEventListener('keydown',function(e){
  if(e.key!=='Enter'||(!e.shiftKey&&!e.ctrlKey&&!e.metaKey))return;
  var ta=document.activeElement;
  if(!ta||ta.tagName!=='TEXTAREA'||!ta.classList.contains('code'))return;
  e.preventDefault();
  var id=ta.id.replace('src-','');
  var focusId=ta.id;
  if(e.shiftKey){
    var all=Array.prototype.slice.call(document.querySelectorAll('textarea[id^="src-"]'));
    var idx=all.indexOf(ta);
    if(idx>=0&&idx+1<all.length)focusId=all[idx+1].id;
  }
  try{sessionStorage.setItem('leanbook-focus',focusId);}catch(err){}
  var btn=document.querySelector('button[name="action"][value="run:'+id+'"]');
  if(btn&&ta.form)ta.form.requestSubmit(btn);
});
document.addEventListener('DOMContentLoaded',function(){
  try{
    var fid=sessionStorage.getItem('leanbook-focus');
    if(fid){
      sessionStorage.removeItem('leanbook-focus');
      var el=document.getElementById(fid);
      if(el){el.focus();}
    }
    document.querySelectorAll('.cell').forEach(function(cell){
      var id=cell.id.replace('cell-','');
      if(sessionStorage.getItem('leanbook-fold-'+id)==='1'){
        var body=document.getElementById('body-'+id);
        if(body)body.style.display='none';
      }
    });
  }catch(err){}
});
// v0.2: cell 摺疊
function foldCell(id){
  var body=document.getElementById('body-'+id);
  if(!body)return;
  var folded=body.style.display==='none';
  body.style.display=folded?'':'none';
  try{sessionStorage.setItem('leanbook-fold-'+id,folded?'0':'1');}catch(err){}
}
// AJAX 化：攔截 form submit，fetch /api/action 後原地替換主區，不整頁重載
function renderAll(){
  if(window.renderMathInElement){
    try{renderMathInElement(document.body,{delimiters:[
      {left:'\\[',right:'\\]',display:true},
      {left:'\\(',right:'\\)',display:false}],throwOnError:false});}catch(e){}
  }
  if(window.mermaid){
    try{
      mermaid.initialize({startOnLoad:false,securityLevel:'strict'});
      var p=mermaid.run({querySelector:'.mermaid'});
      if(p&&p.catch)p.catch(function(e){console.warn('mermaid',e);});
    }catch(e){console.warn('mermaid',e);}
  }
}
document.addEventListener('submit',function(e){
  var form=e.target;
  if(!form||form.tagName!=='FORM')return;
  if(!document.getElementById('nb-main'))return;
  e.preventDefault();
  var fd=new FormData(form);
  var action=(e.submitter&&e.submitter.value)||'';
  fd.set('action',action);
  var body=new URLSearchParams(fd).toString();
  fetch('/api/action',{method:'POST',
    headers:{'Content-Type':'application/x-www-form-urlencoded'},body:body})
  .then(function(r){return r.json();})
  .then(function(j){
    if(!j.html)return;
    var doc2=new DOMParser().parseFromString(j.html,'text/html');
    var newMain=doc2.getElementById('nb-main');
    var oldMain=document.getElementById('nb-main');
    if(newMain&&oldMain)oldMain.innerHTML=newMain.innerHTML;
    var newBar=doc2.querySelector('.nb-toolbar');
    var oldBar=document.querySelector('.nb-toolbar');
    if(newBar&&oldBar)oldBar.innerHTML=newBar.innerHTML;
    // 清掉舊輸出動畫的計時器（DOM 已換掉，舊 interval 會找不到元素報錯）
    for(var i=1;i<10000;i++)clearInterval(i);
    // 輸出區 HTML 區塊的 script（canvas 動畫等）：innerHTML 插入不會執行，手動重跑
    document.querySelectorAll('#nb-main .out script').forEach(function(old){
      var sc=document.createElement('script');
      sc.textContent='(function(){'+old.textContent+'})();';
      old.parentNode.replaceChild(sc,old);
    });
    if(typeof initCells==='function')initCells();
    if(typeof initExplain==='function')initExplain();
    if(typeof renderMathMermaid==='function')renderMathMermaid();
    renderAll();
    try{
      var fid=sessionStorage.getItem('leanbook-focus');
      if(fid){sessionStorage.removeItem('leanbook-focus');
        var el=document.getElementById(fid);if(el)el.focus();}
      document.querySelectorAll('.cell').forEach(function(cell){
        var id=cell.id.replace('cell-','');
        if(sessionStorage.getItem('leanbook-fold-'+id)==='1'){
          var b=document.getElementById('body-'+id);
          if(b)b.style.display='none';
        }
      });
    }catch(err){}
  })
  .catch(function(err){
    console.warn('ajax action failed, fallback submit',err);
    form.submit();
  });
});
// 逐行解說：自動說明（無作者標註時依 pattern 給初學者式解說）
function autoExplain(line){
  var t=line.trim();
  if(!t)return '';
  if(t.indexOf('--')===0)return '註解：作者寫給人看的說明，Lean 會忽略這一行。';
  if(/^import\s/.test(t))return 'import：載入模組「'+t.replace(/^import\s+/,'')+'」，把裡面的定義和定理拿來用。';
  if(/^open\s/.test(t))return 'open：打開命名空間「'+t.replace(/^open\s+/,'')+'」，之後寫名字不用加前綴。';
  if(/^namespace\s/.test(t))return 'namespace：開始一個命名空間，裡面的名字會帶上這個前綴，避免撞名。';
  if(/^end\b/.test(t))return 'end：結束目前的命名空間或區塊。';
  if(/^theorem\s/.test(t))return 'theorem：宣告一個定理。冒號後面是結論，:= 後面是證明；Lean 會檢查證明真的成立。';
  if(/^lemma\s/.test(t))return 'lemma：宣告一個輔助定理（引理），通常是證明大定理時的小步驟。';
  if(/^def\s/.test(t))return 'def：定義一個新的函數或概念，:= 後面是它的內容。';
  if(/^example\b/.test(t))return 'example：一個不取名字的範例命題，證明它成立但不留下來重用。';
  if(/^axiom\s/.test(t))return 'axiom：直接假設存在的東西（原始概念或公理），不定義、不證明。';
  if(/^inductive\s/.test(t))return 'inductive：定義一個歸納型別，列出它所有可能的構造方式。';
  if(/^structure\s/.test(t))return 'structure：定義一個結構型別，把幾個欄位打包在一起。';
  if(/^#check\b/.test(t))return '#check：請 Lean 印出後面東西的型別，檢查自己理解對不對。';
  if(/^#eval\b/.test(t))return '#eval：請 Lean 直接計算後面的式子並印出結果。';
  if(/^\|\s/.test(t))return '歸納/模式分支：處理其中一種情況，=> 後面是這個情況的證明或結果。';
  if(/\binduction\b/.test(t))return 'induction：用數學歸納法證明——先證起點，再證「若 n 成立則 n+1 成立」。';
  if(/\bcases\b/.test(t))return 'cases：分情況討論，把所有可能逐一處理。';
  if(/\bintro\b/.test(t))return 'intro：把假設或變數拿進來，給它一個名字，之後證明裡可以用。';
  if(/\bexact\b/.test(t))return 'exact：直接給出證明項，宣稱它正好就是目標；Lean 會核對型別。';
  if(/\bapply\b/.test(t))return 'apply：套用一個定理或規則，把目標化約成它的前提。';
  if(/\brw\b/.test(t))return 'rw：用等式改寫目標，把左邊換成右邊（或反過來）。';
  if(/\bsimp\b/.test(t))return 'simp：請 Lean 用化簡規則自動化簡，常常能直接解決簡單目標。';
  if(/\bomega\b/.test(t))return 'omega：整數/自然數算術的自動證明器，線性不等式與等式交給它。';
  if(/\brefine\b/.test(t))return 'refine：給出證明的大框架，留幾個洞（?_）之後再補。';
  if(/\bobtain\b/.test(t))return 'obtain：把存在量詞或合取的假設拆開，取出裡面的東西並命名。';
  if(/\bhave\b/.test(t))return 'have：先證明一個中間事實，命名後在後面的證明裡使用。';
  if(/\bconstructor\b/.test(t))return 'constructor：目標是合取或結構時，分別證明每個部分。';
  if(/\bfun\b/.test(t)&&/=>/.test(t))return 'fun x => ...：匿名函數，讀作「把 x 送到 ...」。';
  if(/∀/.test(t))return '∀ 是「對所有」：這句話對每一個這樣的東西都成立。';
  if(/∃/.test(t))return '∃ 是「存在」：至少有一個這樣的東西滿足後面的條件。';
  if(/→/.test(t))return '→ 是「蘊含/函數箭頭」：左邊成立（或輸入）時，右邊成立（或輸出）。';
  if(/∧/.test(t))return '∧ 是「而且」：左右兩邊都要成立。';
  if(/∨/.test(t))return '∨ 是「或者」：左右至少一邊成立。';
  if(/↔/.test(t))return '↔ 是「若且唯若」：左右兩邊等價，可以互推。';
  if(/:=/.test(t))return ':= 後面是定義或證明的內容。';
  return '';
}
// 作者標註：行尾 --@ 解說，或上一行 --@ 解說（套用到下一行）
function lineNote(lines,idx){
  var line=lines[idx]||'';
  var m=line.match(/(?:--@|#@|\/@)\s*(.*)$/);
  if(m&&!/^(--@|#@|\/@)/.test(line.trim()))return m[1].trim();
  if(idx>0){
    var prev=(lines[idx-1]||'').trim();
    var pm=prev.match(/^(?:--@|#@|\/@)\s*(.*)$/);
    if(pm)return pm[1].trim();
  }
  return '';
}
function stripLineNote(line){
  return line.replace(/\s*(?:--@|#@|\/@).*$/,'');
}

// ☰ popup 功能表
function toggleMenu(e){
  if(e)e.stopPropagation();
  var m=document.getElementById('menu-pop');
  if(m)m.style.display=(m.style.display==='none'||!m.style.display)?'flex':'none';
}
document.addEventListener('click',function(e){
  var m=document.getElementById('menu-pop');
  if(m&&m.style.display!=='none'&&!m.contains(e.target))m.style.display='none';
});

// 整段解說：點選程式碼區塊（或按「解說」）→ 在區塊下方顯示整段解說
// 作者 --@ 標註依序彙整；沒有標註時用 autoExplain 自動說明（去重）
function blockExplainHtml(src){
  var lines=src.split('\n');
  var notes=[];
  lines.forEach(function(line,idx){
    var note=lineNote(lines,idx);
    if(note&&notes[notes.length-1]!==note)notes.push(note);
  });
  var items=notes;
  if(!items.length){
    var seen={};
    lines.forEach(function(line){
      var auto=autoExplain(stripLineNote(line));
      if(auto&&!seen[auto]){seen[auto]=1;items.push(auto);}
    });
  }
  if(!items.length)items=['（這段還沒有解說；在程式碼行尾加 --@ 解說 即可）'];
  return '<h4>整段解說</h4><ul>'+items.map(function(t){
    return '<li>'+t.replace(/&/g,'&amp;').replace(/</g,'&lt;')+'</li>';
  }).join('')+'</ul>';
}
function showExplain(id){
  var ta=document.getElementById('src-'+id);
  var box=document.getElementById('explain-'+id);
  if(!ta||!box)return;
  box.innerHTML=blockExplainHtml(ta.value);
  box.style.display='block';
}
function toggleExplain(id){
  var box=document.getElementById('explain-'+id);
  if(box&&box.style.display!=='none'){box.style.display='none';return;}
  showExplain(id);
}
function initExplain(){
  document.querySelectorAll('textarea.code').forEach(function(ta){
    if(ta.dataset.explainBound)return;ta.dataset.explainBound='1';
    ta.addEventListener('click',function(){
      showExplain(ta.id.replace('src-',''));
    });
  });
}
initExplain();

// Mermaid + KaTeX 渲染（CDN，離線顯示原始碼）
function renderMathMermaid(){
  if(window.renderMathInElement){
    try{renderMathInElement(document.getElementById('nb-main')||document.body,{
      delimiters:[{left:'$$',right:'$$',display:true},
                  {left:'$',right:'$',display:false},
                  {left:'\\(',right:'\\)',display:false},
                  {left:'\\[',right:'\\]',display:true}],
      throwOnError:false});}catch(e){console.warn('katex',e);}
  }
  if(window.mermaid){
    try{
      mermaid.initialize({startOnLoad:false,securityLevel:'strict'});
      var p=mermaid.run({querySelector:'.mermaid:not([data-processed])'});
      if(p&&p.catch)p.catch(function(e){console.warn('mermaid',e);});
    }catch(e){console.warn('mermaid',e);}
  }
}
window.addEventListener('load',renderMathMermaid);

// live canvas：cell 用 rubook_live(obj)/rubookLive(obj) 推 frame，這裡接收繪製
// 用法（cell 輸出的 HTML script 裡）：rubookLive('cv', function(ctx, d, cv){ ... })
window.rubookLive = function(canvasId, draw){
  var cv = document.getElementById(canvasId);
  if(!cv) return;
  if(cv._rubookWs) { try{cv._rubookWs.close();}catch(e){} }
  var ws = new WebSocket('ws://' + location.host + '/ws');
  cv._rubookWs = ws;
  ws.onmessage = function(ev){
    var d;
    try{ d = JSON.parse(ev.data); }catch(e){ return; }
    if(d && 'rubook_live' in d) draw(cv.getContext('2d'), d.rubook_live, cv);
  };
};

// live canvas 雙向：把事件送回 cell（rubook_event / rubookEvent 接收）
window.rubookSend = function(canvasId, obj){
  var cv = canvasId ? document.getElementById(canvasId) : null;
  var ws = (cv && cv._rubookWs) || window._rubookWs;
  if(ws && ws.readyState === 1) ws.send(JSON.stringify(obj));
};

// 執行中即時輸出：串流 stdout 附加到目前 cell 的輸出區
(function(){
  var ws = new WebSocket('ws://' + location.host + '/ws');
  window._rubookWs = ws;
  ws.onmessage = function(ev){
    var d;
    try{ d = JSON.parse(ev.data); }catch(e){ return; }
    if(!d || !('rubook_out' in d)) return;
    var outs = document.querySelectorAll('#nb-main .out pre');
    var pre = outs[outs.length - 1];
    if(pre) pre.textContent += d.rubook_out + '\n';
  };
})();

// 自動儲存：編輯後 2 秒 debounce 送 autosave（只存已開啟的 .ipynb）
(function(){
  var timer = null;
  document.addEventListener('input', function(e){
    if(!e.target.matches('textarea[id^=src-]')) return;
    clearTimeout(timer);
    timer = setTimeout(function(){
      var form = document.querySelector('form');
      if(!form) return;
      var data = new URLSearchParams(new FormData(form));
      data.set('action', 'autosave');
      fetch('/api/action', {method: 'POST', body: data}).catch(function(){});
    }, 2000);
  });
})();

// 搜尋：輸入關鍵字捲到第一個符合的 cell 並標示
window.nbSearch = function(q){
  document.querySelectorAll('.cell').forEach(function(c){ c.style.outline = ''; });
  if(!q) return;
  var tas = document.querySelectorAll('textarea[id^=src-]');
  for(var i = 0; i < tas.length; i++){
    if(tas[i].value.indexOf(q) >= 0){
      var cell = tas[i].closest('.cell');
      cell.style.outline = '2px solid #f39c12';
      cell.scrollIntoView({behavior: 'smooth', block: 'center'});
      break;
    }
  }
};

// 快捷鍵：Shift+Enter 執行目前 cell、Ctrl/Cmd+S 儲存、Tab 縮排
document.addEventListener('keydown', function(e){
  var ta = e.target;
  if((e.ctrlKey || e.metaKey) && e.key === 's'){
    e.preventDefault();
    var btn = document.querySelector('button[value=save]');
    if(btn) btn.click();
    return;
  }
  if(!ta.matches || !ta.matches('textarea[id^=src-]')) return;
  if(e.shiftKey && e.key === 'Enter'){
    e.preventDefault();
    var id = ta.id.slice(4);
    var run = document.querySelector('button[value="run:' + id + '"]');
    if(run) run.click();
  } else if(e.key === 'Tab'){
    e.preventDefault();
    var s = ta.selectionStart;
    ta.setRangeText('  ', s, ta.selectionEnd, 'end');
    ta.dispatchEvent(new Event('input', {bubbles: true}));
  }
});

// stale 標記：編輯某格後，後面的 code cell 標記可能過時
document.addEventListener('input', function(e){
  if(!e.target.matches || !e.target.matches('textarea[id^=src-]')) return;
  var cells = Array.prototype.slice.call(document.querySelectorAll('.cell'));
  var idx = cells.indexOf(e.target.closest('.cell'));
  cells.forEach(function(c, i){
    if(i > idx && c.querySelector('textarea[id^=src-]')) c.style.opacity = '0.55';
  });
});
