// 窓の部品が前の返事を使い回さないように、取るたびに違う番地にする
document.addEventListener('htmx:configRequest', e => { if (e.detail.verb == 'get') e.detail.parameters._ = Date.now() });
// プルダウンを開いている間は、自動の書き直しで閉じないようにする
document.addEventListener('htmx:beforeSwap', e => { const s = document.activeElement; if (e.detail.requestConfig.verb == 'get' && s && s.tagName == 'SELECT' && e.detail.target.contains(s)) e.detail.shouldSwap = false });
// 自動で書き直す所のプルダウンは、選び終えたら手放す。ほかは、キーボードで続けて動かせるように持ったままにする
document.addEventListener('change', e => { if (e.target.tagName == 'SELECT' && e.target.closest('#hon-list, #hon-jisho, #pick')) e.target.blur() });
// 字幕の追いかけと、ファイルの送り方。画面はアプリの中から渡すので、流し込みの代わりに、変わるまで待つ取り方をする
const have = () => [...document.querySelectorAll('[data-h]')].map(e => e.id + '.' + e.dataset.h).join();
async function follow(q) {
  for (;;) try {
    const r = await fetch('/next?' + q + '&h=' + have(), { cache: 'no-store' });
    if (r.headers.get('hx-refresh')) return location.reload();
    if (r.status == 200) htmx.swap(document.body, await r.text(), { swapStyle: 'none' }); else if (r.status != 204) throw 0;
  } catch { await new Promise(f => setTimeout(f, 1000)) }
}
// 窓の部品によっては、ファイルの入った用紙の中身がアプリに届かない。先に全部読んで、そのままの並びで送る
const send = XMLHttpRequest.prototype.send;
XMLHttpRequest.prototype.send = function (b) {
  if (!(b instanceof FormData)) return send.call(this, b);
  const k = 'penelope' + Math.random().toString(36).slice(2), p = [];
  for (const [n, v] of b) p.push(`--${k}\r\nContent-Disposition: form-data; name="${n}"` + (v instanceof File ? `; filename="${v.name.replace(/"/g, '%22')}"` : '') + '\r\n\r\n', v, '\r\n');
  p.push(`--${k}--\r\n`); this.setRequestHeader('Content-Type', 'multipart/form-data; boundary=' + k);
  new Response(new Blob(p)).arrayBuffer().then(a => send.call(this, a), () => this.dispatchEvent(new ProgressEvent('error')));
};
// 手元のモデルは大きいので、少しずつ渡す
async function local(i) {
  const say = i.parentNode.querySelector('small'), f = [...i.files];
  for (const x of f) for (let at = 0; at < x.size || !at; at += 8 << 20) {
    const r = await fetch(`/models/part?at=${at}&name=${encodeURIComponent(x.name)}`, { method: 'POST', body: await x.slice(at, at + (8 << 20)).arrayBuffer() }); if (!r.ok) return say.textContent = await r.text();
    say.textContent = `${x.name} ${Math.min(100, Math.round((at + (8 << 20)) / x.size * 100))}%`;
  }
  htmx.ajax('POST', '/models/local', { target: '#models', swap: 'outerHTML', values: { name: f.map(x => x.name) } });
}
