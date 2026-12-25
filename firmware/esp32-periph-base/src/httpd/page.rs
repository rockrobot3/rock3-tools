// SPDX-License-Identifier: Apache-2.0
//! 板端配网页（S36-5 对齐 / P-08 读口鉴权）：零外部依赖，覆盖板侧 11 条白名单路由
//! （state/health/bindings/wifi/reboot/oled/play/cloud/say/dialog），读口与写口统一
//! `X-RR3-Token` 令牌门，写口另带二次确认。

pub(crate) const RR3_BOARD_INDEX_HTML: &str = r#"<!doctype html><html lang="zh"><head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>RR3 机器人</title><style>
body{font-family:system-ui,-apple-system,sans-serif;margin:16px;max-width:560px}
h1{font-size:20px}h2{font-size:15px;margin-top:22px}
input,button{font-size:16px;padding:9px;margin:5px 0;width:100%;box-sizing:border-box}
pre{background:#f4f4f5;padding:10px;border-radius:6px;overflow:auto;font-size:12px}
</style></head><body>
<h1>RR3 机器人 · 板载面板</h1>
<h2>管理令牌</h2>
<input id="tok" type="password" placeholder="管理令牌 (token)" required>
<h2>实时状态</h2><pre id="s">加载中…</pre>
<h2>WiFi 配置（换网后在这里重配）</h2>
<form id="f">
<input id="ssid" placeholder="WiFi 名称 (SSID)" required>
<input id="pass" type="password" placeholder="WiFi 密码">
<button>保存并连接</button></form>
<h2>云 TTS 配置</h2>
<form id="cf">
<input id="base" placeholder="Base URL (http://host:port)" required>
<input id="model" placeholder="TTS 模型" required>
<input id="voice" placeholder="音色" required>
<input id="key" type="password" placeholder="API Key（可选，留空保留旧值）">
<button>保存云配置</button></form>
<h2>OLED 提示</h2>
<form id="of">
<input id="ot" placeholder="ASCII 提示文本（≤63B）" required>
<label><input id="oh" type="checkbox" style="width:auto"> 保持提示</label>
<button>上屏</button></form>
<h2>云朗读</h2>
<form id="sf">
<input id="sy" placeholder="朗读文本" required>
<button>朗读</button></form>
<h2>本地播放（WAV/PCM）</h2>
<input id="pf" type="file" accept="audio/*">
<button id="pb">上传并播放</button>
<h2>对话一轮（16k mono WAV/PCM）</h2>
<input id="df" type="file" accept="audio/*">
<button id="db">触发对话</button>
<h2>动作</h2><button id="rb">重启板子</button>
<h2>结果</h2><pre id="r">—</pre>
<script>
const S=document.getElementById('s'),R=document.getElementById('r');
async function get(p){const j=await (await fetch(p,{headers:{'X-RR3-Token':tok.value}})).json();return j}
async function post(p,b){R.textContent='提交中…';try{const j=await (await fetch(p,{method:'POST',
headers:{'Content-Type':'application/json'},body:JSON.stringify(b)})).json();
R.textContent=JSON.stringify(j,null,1);return j}catch(e){R.textContent='请求失败: '+e;return null}}
async function raw(p,el){if(!el.files.length){R.textContent='请先选择文件';return}
R.textContent='上传中…';try{const j=await (await fetch(p,{method:'POST',
headers:{'X-RR3-Token':tok.value,'Content-Type':'application/octet-stream'},body:el.files[0]})).json();
R.textContent=JSON.stringify(j,null,1)}catch(e){R.textContent='请求失败: '+e}}
async function st(){if(!tok.value){S.textContent='请输入管理令牌后读取';return}
try{const j=await get('/api/board/state');
const h=await get('/api/board/health'),b=await get('/api/board/bindings');
S.textContent='[state]\n'+JSON.stringify(j,null,1)+'\n[health]\n'+JSON.stringify(h,null,1)+'\n[bindings]\n'+JSON.stringify(b,null,1)
}catch(e){S.textContent='读取失败: '+e}}
st();setInterval(st,3000);tok.oninput=st;
document.getElementById('f').onsubmit=async e=>{e.preventDefault();R.textContent='提交中…';
try{const j=await (await fetch('/api/board/wifi',{method:'POST',
headers:{'Content-Type':'application/json'},
body:JSON.stringify({token:tok.value,ssid:ssid.value,pass:pass.value})})).json();
R.textContent=JSON.stringify(j,null,1);
if(j.connected){R.textContent+='\n✅ 已加入新 WiFi（本页可断开，改用新 IP 访问）'}
else if(j.reverted){R.textContent+='\n⚠ 新凭据未连上，已回滚旧凭据'}
}catch(e){R.textContent='请求失败: '+e}st()};
document.getElementById('cf').onsubmit=e=>{e.preventDefault();const b={token:tok.value,
base:base.value,model:model.value,voice:voice.value};if(key.value)b.key=key.value;post('/api/board/cloud',b)};
document.getElementById('of').onsubmit=e=>{e.preventDefault();
post('/api/board/oled',{token:tok.value,text:ot.value,hold:oh.checked})};
document.getElementById('sf').onsubmit=e=>{e.preventDefault();
post('/api/board/say',{token:tok.value,text:sy.value})};
document.getElementById('pb').onclick=()=>raw('/api/board/play',pf);
document.getElementById('db').onclick=()=>raw('/api/board/dialog',df);
document.getElementById('rb').onclick=async()=>{if(!confirm('确认重启？'))return;
R.textContent='重启指令已发…';try{await fetch('/api/board/reboot',{method:'POST',
headers:{'Content-Type':'application/json'},body:JSON.stringify({token:tok.value})})}catch(e){}};
</script></body></html>"#;
