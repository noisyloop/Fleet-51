// Fleet-51 chat UI: bots in a sidebar, one conversation at a time, all bots working at once.
'use strict';

const $ = (s, r = document) => r.querySelector(s);
const el = (tag, attrs = {}, ...kids) => {
  const n = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v == null || v === false) continue;
    if (k === 'class') n.className = v;
    else if (k === 'text') n.textContent = v;
    else if (k.startsWith('on')) n.addEventListener(k.slice(2), v);
    else if (k === 'autofill') continue;
    else n.setAttribute(k, v === true ? '' : v);
  }
  for (const k of kids.flat()) if (k != null) n.append(k instanceof Node ? k : document.createTextNode(String(k)));
  if ((tag === 'input' || tag === 'textarea') && !attrs.autofill) noAutofill(n);
  return n;
};
// No autofill or remembered entries anywhere: what you typed before is never offered again.
function noAutofill(n) {
  n.setAttribute('autocomplete', 'off');
  n.setAttribute('autocorrect', 'off');
  n.setAttribute('autocapitalize', 'off');
  n.setAttribute('data-form-type', 'other');
}
document.querySelectorAll('input, textarea').forEach(noAutofill);
const store = {
  get(k, d) { try { const v = localStorage.getItem('fleet51.' + k); return v == null ? d : JSON.parse(v); } catch { return d; } },
  set(k, v) { try { localStorage.setItem('fleet51.' + k, JSON.stringify(v)); } catch { /* storage unavailable */ } },
};

// ---- avatars --------------------------------------------------------------
const COLORS = { white: '#f2f2f2', brown: '#a8743f', red: '#f0283a', orange: '#ff6a13', amber: '#f59e0b', green: '#3ddc68', teal: '#14b8a6', blue: '#1a84ff', purple: '#8b5cf6', pink: '#f23aa0', gray: '#8a8a8a' };
// Each shape is a polar outline r(θ) on a 100×100 box, or a superellipse.
const SHAPES = {
  circle: (t) => 40,
  cloud: (t) => 36 + 6 * Math.cos(3 * t + 0.5),
  squircle: null,
  sparkle: (t) => 30 + 14 * Math.cos(4 * t),
  flower: (t) => 36 + 5 * Math.cos(6 * t),
  clover: (t) => 34 + 8 * Math.cos(4 * t + Math.PI / 4 * 4),
  pebble: (t) => 34 / Math.sqrt(Math.pow(Math.cos(t + 0.3) / 1.25, 2) + Math.pow(Math.sin(t + 0.3), 2)),
  star: (t) => 32 + 9 * Math.cos(5 * t - Math.PI / 2),
  drop: (t) => 33 * (1 + 0.28 * Math.cos(t + Math.PI * 0.75)),
  gem: null,
  blossom: (t) => 34 + 7 * Math.cos(5 * t + Math.PI / 2),
  burst: (t) => 35 + 5 * Math.cos(8 * t),
  pillow: null,
};
function superellipse(a, b, n, rot = 0) {
  const pts = [];
  for (let i = 0; i < 120; i++) {
    const t = (i / 120) * Math.PI * 2;
    const c = Math.cos(t), s = Math.sin(t);
    let x = a * Math.sign(c) * Math.pow(Math.abs(c), 2 / n);
    let y = b * Math.sign(s) * Math.pow(Math.abs(s), 2 / n);
    [x, y] = [x * Math.cos(rot) - y * Math.sin(rot), x * Math.sin(rot) + y * Math.cos(rot)];
    pts.push([50 + x, 50 + y]);
  }
  return pts;
}
function outline(shape) {
  if (shape === 'squircle') return superellipse(38, 38, 4.5);
  if (shape === 'gem') return superellipse(36, 36, 3.2, Math.PI / 4 + 0.15);
  if (shape === 'pillow') return superellipse(42, 32, 4, -0.12);
  const f = SHAPES[shape] || SHAPES.circle;
  const pts = [];
  for (let i = 0; i < 160; i++) {
    const t = (i / 160) * Math.PI * 2;
    const r = f(t);
    pts.push([50 + r * Math.cos(t), 50 + r * Math.sin(t)]);
  }
  return pts;
}
function avatar(shape, color, size = 48) {
  const NS = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(NS, 'svg');
  svg.setAttribute('viewBox', '0 0 100 100');
  svg.setAttribute('width', size);
  svg.setAttribute('height', size);
  svg.setAttribute('aria-hidden', 'true');
  const path = document.createElementNS(NS, 'path');
  path.setAttribute('d', 'M' + outline(shape).map((p) => p.map((v) => v.toFixed(1)).join(' ')).join('L') + 'Z');
  path.setAttribute('fill', COLORS[color] || COLORS.blue);
  svg.append(path);
  // Alien eyes: big, dark and slanted, with a small highlight.
  const set = (node, attrs) => { Object.entries(attrs).forEach(([k, v]) => node.setAttribute(k, v)); svg.append(node); };
  for (const [x, rot] of [[38, -32], [62, 32]]) {
    set(document.createElementNS(NS, 'ellipse'), { cx: x, cy: 50, rx: 8.5, ry: 13, transform: `rotate(${rot} ${x} 50)`, fill: '#06120a' });
    set(document.createElementNS(NS, 'ellipse'), { cx: x - 2.5, cy: 45, rx: 2.2, ry: 3.2, transform: `rotate(${rot} ${x} 50)`, fill: 'rgba(255,255,255,.8)' });
  }
  return svg;
}

// ---- api --------------------------------------------------------------------
let token = new URLSearchParams(location.search).get('token') || store.get('token', '');
if (new URLSearchParams(location.search).has('token')) { store.set('token', token); history.replaceState(null, '', location.pathname); }
async function api(path, body) {
  const res = await fetch(path, { method: body ? 'POST' : 'GET', headers: { Authorization: 'Bearer ' + token, 'Content-Type': 'application/json' }, body: body ? JSON.stringify(body) : undefined });
  const data = await res.json().catch(() => ({}));
  if (res.status === 401) { showGate(); throw new Error('token required'); }
  if (!res.ok) throw new Error(data.error || res.statusText);
  return data;
}
function showGate() {
  $('#token-gate').hidden = false;
  $('#token-save').onclick = () => { token = $('#token-input').value.replace(/\s+/g, ''); /* the VM shows it in groups of four */ store.set('token', token); location.reload(); };
}

// ---- state -------------------------------------------------------------------
let bots = [];
// A window opened for one bot ("Open in new window") starts on that bot.
let current = new URLSearchParams(location.search).get('bot') || store.get('bot', null);
let installed = [];
let engine = {}; // version of Fleet-51 and of the engine, and where the engine's log is
let suggested = [];
const pulls = new Map();
let runtime = { state: 'checking' };
let defaultModel = 'qwen3:1.7b';
let lastSeq = 0;
let online = true;
let memoryGb = null;
let build = null; // the service's build when this page loaded; a newer one means reload
let freeBytes = null; // free disk space where models go, if known
let keepFree = 2e9; // Fleet-51 never lets a download leave less than this free
let sandbox = false;
let canRunCode = false; // on Windows, without a sandbox yet
let autos = [];
let teams = [];
let prompts = new Map();
let typingEl = null;
let hardware = null; // memory and graphics cards, from /api/models
const progress = new Map(); // bot id → what it is doing while a reply is on its way
const testResults = new Map(); // model → { ok, text } from its last Test

function toast(msg) {
  const t = el('div', { class: 'pill', text: msg, style: 'position:fixed;left:50%;bottom:90px;transform:translateX(-50%);z-index:40' });
  document.body.append(t);
  setTimeout(() => t.remove(), 3500);
}

// ---- sidebar -----------------------------------------------------------------
function renderBots() {
  const q = $('#search').value.toLowerCase();
  const list = bots.filter((b) => !q || b.name.toLowerCase().includes(q)).sort((a, b) => b.updated - a.updated);
  $('#bots').replaceChildren(...list.map((b) => el('button', { class: 'bot' + (b.id === current ? ' active' : ''), onclick: () => select(b.id), oncontextmenu: (e) => openCtx(e, b), 'aria-current': b.id === current ? 'true' : null },
    el('span', { class: 'avatar' }, avatar(b.shape, b.color, 48), b.status === 'working' || b.pending ? el('span', { class: 'busy', title: 'Working' }) : null),
    el('span', { class: 'name', text: b.name }),
    el('span', { class: 'preview', text: preview(b) }))));
  $('#empty').hidden = bots.length > 0;
}
function preview(b) {
  if (b.status === 'working') return 'Thinking…';
  return (b.preview || 'Say hello').replace(/[*_`#>]+/g, '').replace(/\s+/g, ' ').trim();
}

// Right-click (or long-press) on a bot.
let ctxBot = null;
function openCtx(e, b) {
  e.preventDefault();
  ctxBot = b;
  const m = $('#ctx');
  m.hidden = false;
  const x = Math.min(e.clientX, innerWidth - m.offsetWidth - 8);
  const y = Math.min(e.clientY, innerHeight - m.offsetHeight - 8);
  m.style.left = `${Math.max(8, x)}px`;
  m.style.top = `${Math.max(8, y)}px`;
  m.querySelector('button').focus();
}
async function clearChat(b) {
  if (!b || !confirm(`Clear your chat with ${b.name}? The messages are removed and ${b.name} starts fresh. Files and automations stay.`)) return;
  try { await api(`/api/bots/${b.id}/clear`, {}); } catch (e) { toast(e.message); }
}
async function deleteBot(b) {
  if (!b || !confirm(`Delete ${b.name}? Its chat and automations are removed. Its files stay in ${b.folder}.`)) return;
  await api(`/api/bots/${b.id}/delete`, {}).catch((e) => toast(e.message));
  if (current === b.id) { current = null; $('#msgs').replaceChildren(); }
  await refresh();
}

// ---- conversation --------------------------------------------------------------
function bot() { return bots.find((b) => b.id === current); }

// `open` is true when the user picked the bot; on a phone that switches from the list to the chat.
async function select(id, open = true) {
  current = id;
  store.set('bot', id);
  if (open) document.getElementById('app').classList.add('in-chat');
  renderBots();
  renderHead();
  $('#msgs').replaceChildren();
  lastSeq = 0;
  prompts = new Map();
  typingEl = null;
  // Files added for another bot went to that bot's folder.
  attaching = [];
  renderPending();
  const b = bot();
  if (!b) return;
  try {
    for (const e of await api(`/api/bots/${id}/messages?since=0`)) render(e);
  } catch (e) { toast(e.message); }
  if (!$('#msgs').children.length) hello(b);
  updateTyping();
  $('#input').focus();
}

function hello(b) {
  $('#msgs').append(el('div', { class: 'hello' }, el('div', { class: 'big-avatar' }, avatar(b.shape, b.color, 120)), el('div', { text: `Hi, I'm ${b.name}. Ask me anything.` }), el('div', { class: 'muted', text: `Running ${b.model || 'a local model'} on this computer` })));
}

function modelInfo(name) { return installed.find((m) => m.name === name || m.name === name + ':latest'); }
function renderThink() {
  const b = bot();
  const t = $('#btn-think');
  t.hidden = !b;
  if (!b) return;
  // Ollama says which models have a thinking mode; for the others Think would do nothing.
  const m = modelInfo(b.model);
  const can = !m || m.thinking !== false;
  t.disabled = !can;
  t.setAttribute('aria-pressed', String(can && !!b.think));
  t.textContent = !can ? 'Think: n/a' : b.think ? 'Think: on' : 'Think: off';
  t.title = !can ? `${b.model} has no thinking mode, so it always answers straight away. Models such as qwen3 can think first.`
    : b.think ? 'The model reasons before answering (shown in the chat). Slower. A change applies from your next message.'
    : 'Faster replies without reasoning. A change applies from your next message.';
}
// Will this bot's model fit, and can it use tools: shown next to the model menu when it matters.
function renderFit() {
  const b = bot();
  const m = b && modelInfo(b.model);
  const f = $('#fit-note');
  const fit = m && !m.cloud && m.fit;
  const warn = fit && (fit.verdict === 'no' || fit.verdict === 'tight');
  f.hidden = !warn;
  if (warn) { f.className = 'fit ' + fit.verdict; f.textContent = fit.verdict === 'no' ? '⚠ Too big for this computer' : '⚠ Tight on memory'; f.title = fit.detail; }
  $('#tools-note').hidden = !(m && m.tools === false && !m.cloud);
}
function fitBadge(fit) {
  if (!fit || fit.verdict === 'unknown') return null;
  return el('span', { class: 'fit' + (fit.verdict === 'no' || fit.verdict === 'tight' ? ' ' + fit.verdict : ''), title: fit.detail, text: fit.label });
}

function renderCode() {
  const b = bot();
  const c = $('#btn-code');
  c.hidden = !b || !canRunCode;
  if (c.hidden) return;
  c.setAttribute('aria-pressed', String(!!b.run_code));
  c.textContent = b.run_code ? 'Run code: on' : 'Run code: off';
  c.title = !sandbox
    ? (b.run_code ? 'This bot can run code on this computer, without a sandbox (Windows has none in Fleet-51 yet). 60 seconds at most.' : 'This bot cannot run programs. On Windows, code runs without a sandbox.')
    : b.run_code ? 'This bot can run code in a sandbox: no internet, only its own folder, 60 seconds at most.' : 'This bot cannot run programs. Turn on to let it test the code it writes, inside a sandbox.';
}
async function toggleCode() {
  const b = bot();
  if (!b) return;
  const ask = sandbox
    ? `Let ${b.name} run code?\n\nIt runs in a sandbox: no internet, it can only change files in its own folder (${b.folder}), the rest of your home folder is hidden, and each run stops after 60 seconds. You can undo its file changes.`
    : `Let ${b.name} run code WITHOUT a sandbox?\n\nOn Windows, Fleet-51 can't sandbox code yet. Code ${b.name} runs starts in its folder (${b.folder}) and stops after 60 seconds, but it can reach the internet and read, change or delete anything your user account can. Undo only covers ${b.name}'s folder.\n\nOnly switch this on if you trust what you ask it to do.`;
  if (!b.run_code && !confirm(ask)) return;
  try { Object.assign(b, await api(`/api/bots/${b.id}/run-code`, { run_code: !b.run_code })); renderCode(); } catch (e) { toast(e.message); }
}

function renderHead() {
  renderThink();
  renderCode();
  const b = bot();
  $('#head-avatar').replaceChildren(b ? avatar(b.shape, b.color, 30) : '');
  $('#head-name').textContent = b ? b.name : '';
  $('#input').placeholder = b ? `Message ${b.name}` : 'Message';
  renderModelSelect();
}

const CLOUD_NOTE = '☁ Cloud model: runs on Ollama\'s servers, so your messages leave this computer and it needs the internet';
function isCloud(name) { return installed.some((m) => m.name === name && m.cloud); }
function renderCloud() {
  const b = bot();
  const c = $('#cloud-note');
  c.hidden = !b || !isCloud(b.model);
  c.title = CLOUD_NOTE;
}

function renderModelSelect() {
  renderCloud();
  renderUpgrade();
  renderThink();
  renderFit();
  const b = bot();
  const sel = $('#model-select');
  const names = [...new Set([...(installed.map((m) => m.name)), ...(b && b.model ? [b.model] : [])])];
  sel.replaceChildren(...names.map((n) => {
    const p = pulls.get(n);
    const have = installed.some((m) => m.name === n);
    const cloud = installed.some((m) => m.name === n && m.cloud);
    const m = modelInfo(n);
    const warn = m && !m.cloud && m.fit && m.fit.verdict === 'no' ? ' — too big' : m && m.tools === false && !m.cloud ? ' — limited tools' : '';
    const label = have ? (cloud ? `${n} ☁ cloud` : n + warn) : p && !p.done ? `${n} (downloading ${pct(p)}%)` : `${n} (not downloaded)`;
    return el('option', { value: n, selected: b && b.model === n }, label);
  }), el('option', { value: '__more' }, 'Get more models…'));
  sel.disabled = !b;
}

function scrollDown(force) {
  const m = $('#msgs');
  if (force || m.scrollHeight - m.scrollTop - m.clientHeight < 120) m.scrollTop = m.scrollHeight;
}

// A small, safe Markdown subset: paragraphs, lists, **bold**, `code` and ``` blocks.
function markdown(text) {
  const frag = document.createDocumentFragment();
  const parts = text.split(/```[^\n]*\n?/);
  parts.forEach((part, i) => {
    if (i % 2 === 1) { frag.append(el('pre', {}, el('code', { text: part.replace(/\n$/, '') }))); return; }
    let list = null;
    for (const block of part.split(/\n{2,}/)) {
      const lines = block.split('\n').filter((l) => l.trim());
      if (!lines.length) continue;
      if (lines.every((l) => /^\s*([-*]|\d+\.)\s+/.test(l))) {
        list = el('ul');
        for (const l of lines) list.append(el('li', {}, inline(l.replace(/^\s*([-*]|\d+\.)\s+/, ''))));
        frag.append(list);
      } else {
        frag.append(el('p', {}, inline(lines.join('\n'))));
      }
    }
  });
  return frag;
}
function inline(s) {
  const out = [];
  const re = /(\*\*[^*]+\*\*|`[^`]+`)/g;
  let last = 0, m;
  while ((m = re.exec(s))) {
    if (m.index > last) out.push(s.slice(last, m.index));
    out.push(m[0].startsWith('**') ? el('b', { text: m[0].slice(2, -2) }) : el('code', { text: m[0].slice(1, -1) }));
    last = m.index + m[0].length;
  }
  out.push(s.slice(last));
  return out;
}

function add(node) {
  const m = $('#msgs');
  m.querySelector('.hello')?.remove();
  if (typingEl) m.insertBefore(node, typingEl); else m.append(node);
  scrollDown();
}

function render(e) {
  if (e.seq <= lastSeq) return;
  lastSeq = e.seq;
  switch (e.type) {
    case 'prompt_queued': {
      const st = el('span', { class: 'st' });
      const files = (e.attachments || []).length ? el('div', { class: 'files' }, e.attachments.map((n) => el('span', { class: 'chip', title: 'Show in Finder', onclick: () => reveal(n) }, el('span', { text: `📎 ${n}` })))) : null;
      // A team's turn: the bot was sent the team chat; show it folded, under the team's name.
      const body = e.team ? [el('span', { class: 'team-tag' }, '👥 ' + e.team), el('details', { class: 'team-prompt' }, el('summary', { text: 'Its turn in the team chat' }), e.text)] : [e.text];
      add(el('div', { class: 'm-user' }, e.automation ? el('span', { class: 'auto-tag' }, '⚡ ' + e.automation) : null, files, ...body, st));
      prompts.set(e.id, st);
      scrollDown(true);
      break;
    }
    case 'reasoning': progress.delete(current); add(el('details', { class: 'm-reason' }, el('summary', { text: 'Reasoning' }), el('div', { class: 'm-reason-body', text: e.text }))); updateTyping(); break;
    case 'text': progress.delete(current); add(el('div', { class: 'm-bot' }, markdown(e.text))); updateTyping(); break;
    case 'cancelled': progress.delete(current); add(el('div', { class: 'm-sys', text: 'Stopped. Send a message to carry on.' })); break;
    case 'checkpoint': {
      const btn = el('button', { type: 'button', 'data-checkpoint': e.id, onclick: () => undo(e.id, btn) }, 'Undo');
      add(el('div', { class: 'm-undo' }, el('span', { text: 'Files changed in this reply' }), btn));
      break;
    }
    case 'undone': {
      const b = document.querySelector(`[data-checkpoint="${CSS.escape(e.id)}"]`);
      if (b) { b.disabled = true; b.textContent = 'Undone'; }
      add(el('div', { class: 'm-sys', text: 'Files put back to how they were before that reply' }));
      break;
    }
    case 'cleared': $('#msgs').replaceChildren(); typingEl = null; { const b = bot(); if (b) hello(b); } break;
    case 'tool_call': {
      const a = e.input || {};
      if (e.name === 'run_command') { add(el('div', { class: 'm-tool' }, 'Ran ', el('code', { text: String(a.command || '').slice(0, 120) }))); break; }
      if ((e.name === 'write_file' || e.name === 'edit_file') && a.path) {
        add(el('div', { class: 'm-file' }, `${e.name === 'write_file' ? 'Wrote' : 'Edited'} `, el('code', { text: String(a.path).slice(0, 80) }), el('button', { type: 'button', onclick: () => reveal(String(a.path)) }, 'Show in Finder')));
        break;
      }
      const what = a.path || a.file_path || a.command || a.pattern || '';
      add(el('div', { class: 'm-tool', text: `Used ${e.name.replace(/_/g, ' ')}${what ? ' · ' + String(what).slice(0, 80) : ''}` }));
      break;
    }
    case 'turn_done': if (!e.ok && e.summary) add(el('div', { class: 'm-error', text: friendlyError(e.summary) })); break;
    case 'note': if (e.level === 'error' || e.level === 'warn') add(el('div', { class: 'm-error', text: e.message })); else if (e.level === 'info') add(el('div', { class: 'm-sys', text: e.message })); break;
    case 'model_changed': add(el('div', { class: 'm-sys', text: `Switched to ${e.model}` })); break;
    case 'run_code_changed': add(el('div', { class: 'm-sys', text: e.run_code ? (sandbox ? 'Running code on: only inside a sandbox, in this bot\'s folder' : 'Running code on: not sandboxed on Windows, starts in this bot\'s folder') : 'Running code off' })); break;
    case 'think_changed': add(el('div', { class: 'm-sys', text: e.think ? 'Thinking on, from your next message: replies show their reasoning' : 'Thinking off, from your next message: faster replies' })); break;
  }
}
async function undo(id, btn) {
  const b = bot();
  if (!b || !confirm(`Put ${b.name}'s folder back to how it was before this reply? Changes from later replies are undone too.`)) return;
  btn.disabled = true;
  try { await api(`/api/bots/${b.id}/undo`, { checkpoint: id }); } catch (e) { btn.disabled = false; toast(e.message); }
}
function friendlyError(msg) {
  if (/not found|pull/i.test(msg)) return `This model isn't downloaded yet. Pick another from the menu above, or download it in Models. (${msg})`;
  if (/compute error|llama-server/i.test(msg)) return `The model engine failed while running this model. It is often too big for this computer's memory, or newer than your Ollama; try a smaller size (quantization), another model, or update Ollama.${engine.log ? ` Details: ${engine.log}` : ''} (${msg})`;
  if (/sent nothing for/i.test(msg)) return `The model stopped responding, so this reply was given up. It is probably too big for this computer (see Models for what fits), or the engine is stuck: try again, or pick a smaller model. (${msg})`;
  if (/lost contact|cannot reach|connection/i.test(msg)) return `The model engine is not responding. It may still be starting, or this model crashed it. (${msg})`;
  return msg;
}

// What a bot is doing while its reply is on the way, from the progress it reports.
const PHASE = { loading: 'Loading the model into memory (big models take a while)…', reading: 'Reading the conversation…', thinking: 'Thinking…', writing: 'Writing…', tool: 'Using its tools…' };
function workingView(p, name) {
  const label = !p ? 'Working…' : p.phase === 'tool' ? (p.preview || PHASE.tool) : PHASE[p.phase] || 'Working…';
  const size = p && p.phase === 'thinking' && p.chars ? ` (${p.chars.toLocaleString()} characters so far)` : '';
  const preview = p && (p.phase === 'writing' || p.phase === 'thinking') && p.preview ? el('div', { class: 'preview', text: p.preview }) : null;
  return [el('div', { class: 'phase' }, el('div', { class: 'typing' }, el('span'), el('span'), el('span')), el('span', { text: `${name ? name + ' · ' : ''}${label}${size}` })), preview];
}
function updateTyping() {
  const b = bot();
  const busy = b && (b.status === 'working' || b.pending > 0);
  $('#btn-stop').hidden = !busy;
  if (busy) {
    if (!typingEl) { typingEl = el('div', { class: 'working', 'aria-label': 'Working' }); $('#msgs').append(typingEl); }
    typingEl.replaceChildren(...workingView(progress.get(b.id)).filter(Boolean));
    scrollDown();
  } else if (typingEl) {
    typingEl.remove();
    typingEl = null;
  }
}
async function stopReply() {
  const b = bot();
  if (!b) return;
  try { await api(`/api/bots/${b.id}/stop`, {}); } catch (e) { toast(e.message); }
}

async function send(ev) {
  ev.preventDefault();
  const text = $('#input').value.trim();
  const b = bot();
  if (attaching.some((a) => a.busy)) { toast('Wait for the files to finish adding'); return; }
  const attachments = attaching.filter((a) => a.name).map((a) => a.name);
  if ((!text && !attachments.length) || !b) return;
  $('#input').value = '';
  autosize();
  const kept = attaching;
  attaching = [];
  renderPending();
  try { await api(`/api/bots/${b.id}/messages`, { text, attachments }); } catch (e) { toast(e.message); $('#input').value = text; attaching = kept; renderPending(); }
}

// ---- adding files ------------------------------------------------------------------
// Files are copied into the bot's folder as soon as they are picked or dropped, then sent along
// with the next message.
let attaching = [];
const FILE_ICON = { image: '🖼', pdf: '📄', word: '📄', text: '📝', other: '📎' };
function renderPending() {
  const p = $('#pending');
  p.hidden = !attaching.length;
  p.replaceChildren(...attaching.map((a) => el('span', { class: 'chip' + (a.busy ? ' busy' : '') + (a.note ? ' warn' : ''), title: a.note || (a.text_file ? `The bot reads its text from ${a.text_file}` : a.name || a.label) },
    el('span', { text: `${FILE_ICON[a.kind] || '📎'} ${a.name || a.label}${a.busy ? ' · adding…' : ''}` }),
    el('button', { type: 'button', 'aria-label': `Remove ${a.name || a.label}`, onclick: () => { attaching = attaching.filter((x) => x !== a); renderPending(); } }, '×'))));
}
async function addFiles(list) {
  const b = bot();
  if (!b) return;
  for (const f of list) {
    if (f.size > 50 * 1024 * 1024) { toast(`${f.name} is too big (the limit is 50 MB)`); continue; }
    const a = { label: f.name, busy: true };
    attaching.push(a);
    renderPending();
    try {
      const res = await fetch(`/api/bots/${b.id}/files?name=${encodeURIComponent(f.name)}`, { method: 'POST', headers: { Authorization: 'Bearer ' + token }, body: f });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) throw new Error(data.error || res.statusText);
      Object.assign(a, data, { busy: false });
      if (data.kind === 'image' && !isVision(b.model)) toast(`${b.model} can't see images. Try a model that can, like gemma4 or qwen2.5vl (Models).`);
      if (data.note) toast(`${data.name}: ${data.note}`);
    } catch (e) {
      attaching = attaching.filter((x) => x !== a);
      toast(`${f.name}: ${e.message}`);
    }
    renderPending();
  }
}
function isVision(name) { return installed.some((m) => m.name === name && m.vision); }
function reveal(path) { const b = bot(); if (b) api(`/api/bots/${b.id}/reveal`, path ? { path } : {}).catch((e) => toast(e.message)); }
function autosize() { const t = $('#input'); t.style.height = 'auto'; t.style.height = Math.min(t.scrollHeight, 200) + 'px'; }

// ---- new bot ---------------------------------------------------------------------
let shapes = Object.keys(SHAPES);
let colorNames = Object.keys(COLORS);
const nb = { shape: 'cloud', color: 'green' };
function openNewBot() {
  nb.shape = shapes[Math.floor(Math.random() * shapes.length)];
  nb.color = 'green';
  $('#nb-name').value = '';
  drawNewBot();
  $('#new-bot').showModal();
  $('#nb-name').focus();
}
function drawNewBot() {
  $('#nb-preview').replaceChildren(avatar(nb.shape, nb.color, 120));
  $('#nb-shapes').replaceChildren(...shapes.map((s) => el('button', { type: 'button', role: 'radio', 'aria-checked': String(s === nb.shape), 'aria-label': s, onclick: () => { nb.shape = s; drawNewBot(); } }, avatar(s, nb.color, 48))));
  $('#nb-colors').replaceChildren(...colorNames.map((c) => el('button', { type: 'button', role: 'radio', 'aria-checked': String(c === nb.color), 'aria-label': c, style: `background:${COLORS[c]}`, onclick: () => { nb.color = c; drawNewBot(); } })));
}
async function createBot(ev) {
  ev.preventDefault();
  const name = $('#nb-name').value.trim();
  if (!name) { $('#nb-name').focus(); return; }
  try {
    const b = await api('/api/bots', { name, shape: nb.shape, color: nb.color });
    $('#new-bot').close();
    await refresh();
    select(b.id);
  } catch (e) { toast(e.message); }
}

// ---- models ------------------------------------------------------------------------
function pct(p) { return p.total ? Math.floor((p.completed * 100) / p.total) : 0; }
const gb = (b) => `${(b / 1e9).toFixed(1)} GB`;
// Would a download of this size leave enough free space? Unknown sizes are checked as they download.
function fits(bytes) { return bytes == null || freeBytes == null || bytes + keepFree <= freeBytes; }
// What is running and where to look when something fails; the total makes cleaning up easy.
function engineFooter() {
  const used = installed.filter((m) => !m.cloud).reduce((n, m) => n + (m.size || 0), 0);
  const bits = [`Fleet-51 ${engine.version || ''}${build ? ` (build ${String(build).slice(0, 8)})` : ''}`.trim(), engine.ollama ? `engine (Ollama) ${engine.ollama}` : null, installed.length ? `models use ${gb(used)}` : null].filter(Boolean);
  return el('div', { class: 'model-list' }, el('h3', { text: 'About' }),
    engine.older ? el('div', { class: 'offline-note', text: `Your Ollama (${engine.ollama}) is older than ${engine.tested}, the version Fleet-51 is tested with. Newer models, especially ones that see images, may fail to run. Update Ollama, then restart Fleet-51.` }) : null,
    el('div', { class: 'muted', text: bits.join(' · ') }),
    engine.log ? el('div', { class: 'muted', text: `Engine log (open it when a model fails): ${engine.log}` }) : null);
}
// Sizes and speeds in words.
const mbps = (b) => b >= 1e6 ? `${(b / 1e6).toFixed(1)} MB/s` : `${Math.round(b / 1e3)} kB/s`;
function dur(sec) {
  if (sec < 60) return `${sec} s`;
  if (sec < 3600) return `${Math.round(sec / 60)} min`;
  return `${Math.floor(sec / 3600)} h ${Math.round((sec % 3600) / 60)} min`;
}
// A download's state in words: Ollama reports "pulling <digest>" for each part.
function pullText(p) {
  const st = /^pulling [0-9a-f]{6,}/.test(p.status || '') ? 'downloading' : p.status === 'pulling manifest' ? 'starting' : (p.status || 'starting');
  const bits = [st];
  if (p.total) bits.push(`${gb(p.completed)} of ${gb(p.total)}`);
  if (p.speed) bits.push(mbps(p.speed));
  if (p.eta != null && p.speed) bits.push(`about ${dur(p.eta)} left`);
  return bits.join(' · ');
}
// What this computer has, for the top of Models.
function hardwareText() {
  if (!hardware || !hardware.ram_total) return memoryGb ? `This computer: ${memoryGb} GB of memory.` : '';
  const ram = `${gb(hardware.ram_total)} of memory${hardware.ram_available != null ? ` (${gb(hardware.ram_available)} free)` : ''}`;
  const gpus = (hardware.gpus || []).map((g) => `${g.name}, ${gb(g.vram_total)} (${gb(g.vram_free)} free)`);
  return `This computer: ${ram} · ${gpus.length ? 'graphics: ' + gpus.join('; ') : 'no graphics card found, so models run on the processor'}. Each model below says whether it fits.`;
}
async function testModel(m, btn) {
  btn.disabled = true;
  btn.textContent = 'Testing…';
  testResults.set(m.name, { busy: true, text: 'Testing: loading it and saying hello…' });
  renderModelsDialog();
  try {
    const r = await api('/api/models/test', { name: m.name });
    testResults.set(m.name, { ok: true, text: `✓ Works here: “${(r.reply || '(no words)').slice(0, 80)}” in ${r.seconds.toFixed(1)} s` });
  } catch (e) { testResults.set(m.name, { ok: false, text: `✗ Failed: ${friendlyError(e.message)}` }); }
  renderModelsDialog();
  loadModels().then(renderModelsDialog);
}
async function deleteModel(m) {
  const size = m.cloud ? '' : ` This frees ${(m.size / 1e9).toFixed(1)} GB; you can download it again later.`;
  const users = m.used_by || [];
  const who = users.length ? `\n\n${listWords(users)} ${users.length === 1 ? 'uses' : 'use'} it and will switch to another downloaded model.` : '';
  if (!confirm(`Delete the model ${m.name}?${size}${who}`)) return;
  try {
    const r = await api('/api/models/delete', { name: m.name });
    installed = installed.filter((x) => x.name !== m.name);
    testResults.delete(m.name);
    renderModelsDialog();
    const moved = r.switched || [];
    toast(!moved.length ? `Deleted ${m.name}` : r.to ? `Deleted ${m.name}. ${listWords(moved)} now ${moved.length === 1 ? 'uses' : 'use'} ${r.to}.` : `Deleted ${m.name}. ${listWords(moved)} ${moved.length === 1 ? 'has' : 'have'} no model now: download one.`);
    await loadModels();
    await refresh();
  } catch (e) { toast(e.message); }
}
async function loadModels() {
  try {
    const m = await api('/api/models');
    installed = m.installed || [];
    suggested = m.suggested || [];
    freeBytes = m.free_bytes ?? null;
    keepFree = m.keep_free_bytes || keepFree;
    hardware = m.hardware || hardware;
    for (const p of m.pulls || []) pulls.set(p.name, p);
  } catch { /* engine not ready yet */ }
  renderModelSelect();
  renderSetup();
  renderTray();
}
// Downloads in progress, under the bot list; a click opens Models.
function renderTray() {
  const active = [...pulls.values()].filter((p) => !p.done);
  const t = $('#dl-tray');
  t.hidden = !active.length;
  if (!active.length) return;
  t.replaceChildren(...active.map((p) => el('div', {},
    el('div', { text: `⬇ ${p.name} · ${pct(p)}%` }),
    el('div', { class: 'bar' }, el('div', { style: `width:${pct(p)}%` })),
    el('div', { class: 'sub', text: pullText(p) }))));
}
async function cancelDownload(name) {
  try { await api('/api/models/cancel', { name }); } catch (e) { toast(e.message); }
}
async function download(name, fit) {
  name = name.trim();
  if (!name) return;
  if (fit && fit.verdict === 'no' && !confirm(`${name} is too big for this computer.\n\n${fit.detail}\n\nDownload it anyway?`)) return;
  try {
    // The service turns Hugging Face links into the name Ollama downloads (hf.co/owner/repo).
    const r = await api('/api/models/pull', { name });
    name = r.pulling || name;
    pulls.set(name, { name, status: 'starting', completed: 0, total: 0, done: false }); renderModelsDialog(); renderSetup();
  } catch (e) { toast(e.message); }
}
// The line under a downloaded model: whether it fits, its size and abilities, who uses it, and
// whether it is loaded right now (and where), plus its last Test.
function installedSub(m) {
  if (m.cloud) return CLOUD_NOTE;
  const bits = [`${(m.size / 1e9).toFixed(1)} GB`];
  if (m.name.startsWith('hf.co/')) bits.push('from Hugging Face');
  if (m.vision) bits.push('sees images');
  if (m.thinking) bits.push('can think');
  if (m.tools === false) bits.push('limited tool use (not good for files and code)');
  if ((m.used_by || []).length) bits.push(`used by ${listWords(m.used_by)}`);
  if (m.loaded) { const share = m.loaded.size ? Math.round((100 * (m.loaded.size_vram || 0)) / m.loaded.size) : 0; bits.push(`loaded now, ${share >= 99 ? 'on the graphics card' : share > 0 ? `${share}% on the graphics card, the rest on the processor` : 'on the processor'}`); }
  const t = testResults.get(m.name);
  return [fitBadge(m.fit), ' ' + bits.join(' · '), t && !t.busy ? el('div', { class: t.ok ? 'ok-test' : 'bad-test', text: t.text }) : null];
}
// Size and fit of a model typed by name, looked up once (Ollama's registry knows the size).
const sizeInfo = new Map();
let lookUpTimer = null;
function lookUp(name) {
  if (sizeInfo.has(name)) return;
  clearTimeout(lookUpTimer);
  lookUpTimer = setTimeout(async () => {
    if (sizeInfo.has(name) || name !== modelQuery) return;
    sizeInfo.set(name, { loading: true });
    try { sizeInfo.set(name, await api(`/api/models/info?name=${encodeURIComponent(name)}`)); } catch { sizeInfo.set(name, { bytes: null }); }
    renderModelsDialog();
  }, 500);
}
// Models dialog: a find box that filters both lists as you type, and downloads by exact name.
let modelQuery = '';
const modelLists = el('div', { class: 'model-lists' });
const modelFind = el('input', { type: 'text', placeholder: 'Find a model, type a name like qwen3:8b, or paste a Hugging Face link', 'aria-label': 'Find a model', spellcheck: 'false', oninput: (e) => { modelQuery = e.target.value.trim(); renderModelsDialog(); }, onkeydown: (e) => { if (e.key === 'Enter') { e.preventDefault(); if (modelQuery) download(modelQuery); } } });
function renderModelsDialog() {
  if (!$('#models-dlg').open) return;
  const q = modelQuery.toLowerCase();
  const match = (s) => !q || s.toLowerCase().includes(q);
  const have = (n) => installed.some((m) => m.name === n || m.name === n + ':latest');
  const row = (name, sub, action) => {
    const p = pulls.get(name);
    return el('div', { class: 'mrow' }, el('b', { text: name }), action, el('div', { class: 'sub' }, p && !p.done ? `${pullText(p)} · ${pct(p)}%` : p && p.error && p.error !== 'cancelled' ? `Failed: ${p.error}` : sub), p && !p.done ? el('div', { class: 'bar' }, el('div', { style: `width:${pct(p)}%` })) : null);
  };
  const shown = suggested.filter((s) => !have(s.name) && match(`${s.name} ${s.note}`));
  const exact = q && !installed.some((m) => m.name === modelQuery) && !suggested.some((s) => s.name === modelQuery);
  const valid = /^[a-z0-9][a-z0-9._\/-]*(:[a-z0-9._-]+)?$/i.test(modelQuery);
  const hf = hfName(modelQuery);
  // Offer "download this exact name" when it looks like a real name, not a search word.
  const asked = exact && valid && !hf && (!shown.length || modelQuery.includes(':'));
  if (asked && !/cloud/.test(modelQuery)) lookUp(modelQuery);
  const info = asked ? sizeInfo.get(modelQuery) : null;
  const byName = hf ? hfRepoRow(hf.repo, hf.quant) : asked ? el('div', { class: 'mrow' }, el('b', { text: modelQuery }),
    el('button', { type: 'button', class: 'pill', disabled: !online || (info && info.bytes != null && !fits(info.bytes)), onclick: () => download(modelQuery, info && info.fit) }, info && info.fit && info.fit.verdict === 'no' ? 'Download anyway' : 'Download'),
    el('div', { class: 'sub' }, /cloud/.test(modelQuery) ? '☁ A cloud model: it runs on Ollama\'s servers, so chats with it leave this computer.'
      : !info || info.loading ? 'Checking its size…'
      : info.bytes == null ? 'Downloads this exact name from Ollama. Its size could not be checked: some models are hundreds of GB.'
      : [fitBadge(info.fit), ` ${gb(info.bytes)}${fits(info.bytes) ? '' : ` · too big for the ${gb(freeBytes)} free on this disk`}`])) : null;
  const mine = installed.filter((m) => match(`${m.name}${m.vision ? ' sees images vision' : ''}${m.cloud ? ' cloud' : ''}`));
  // The find box stays put (re-rendering it would lose focus); only the lists below change.
  if (!modelFind.isConnected) $('#models-body').replaceChildren(el('div', { class: 'custom-model' }, modelFind), modelLists);
  modelLists.replaceChildren(...[
    online ? null : el('div', { class: 'offline-note', text: "You're offline. Your downloaded models still work; downloading new ones needs the internet." }),
    byName,
    el('div', { class: 'model-list' }, el('h3', { text: 'On this computer' }),
      hardwareText() ? el('div', { class: 'hw-note', text: hardwareText() }) : null,
      mine.length ? mine.map((m) => row(m.name, installedSub(m), el('span', {}, m.cloud ? null : el('button', { type: 'button', class: 'pill', disabled: testResults.get(m.name)?.busy, title: 'Say hello to this model to see whether it runs on this computer', onclick: (e) => testModel(m, e.currentTarget) }, testResults.get(m.name)?.busy ? 'Testing…' : 'Test'), ' ',
        el('button', { type: 'button', class: 'pill', title: (m.used_by || []).length ? `Used by ${listWords(m.used_by)}; they switch to another model` : 'Delete this model to free its disk space', onclick: () => deleteModel(m) }, 'Delete')))) : el('div', { class: 'muted', text: q && installed.length ? 'No downloaded model matches.' : 'None yet.' })),
    el('div', { class: 'model-list' }, el('h3', { text: 'Free models to download' }),
      freeBytes != null ? el('div', { class: 'muted', text: `${gb(freeBytes)} of disk space free for models.` }) : null,
      shown.length ? shown.map((s) => {
        const p = pulls.get(s.name);
        const ok = fits(s.bytes);
        const busy = p && !p.done;
        return row(s.name, ok ? [fitBadge(s.fit), ` ${s.size} · ${s.note}`] : `${s.size} · too big for the ${gb(freeBytes)} free here (Fleet-51 keeps ${gb(keepFree)} free)`, busy
          ? el('button', { type: 'button', class: 'pill', onclick: () => cancelDownload(s.name) }, 'Cancel')
          : el('button', { type: 'button', class: 'pill', disabled: !online || !ok, onclick: () => download(s.name, s.fit) }, !ok ? 'No disk space' : s.fit && s.fit.verdict === 'no' ? 'Download anyway' : 'Download'));
      }) : el('div', { class: 'muted', text: q ? 'No suggested model matches.' : 'You have them all.' })),
    hfSection(),
    engineFooter(),
    hf ? null : el('a', { class: 'browse', href: `https://ollama.com/search${q ? '?q=' + encodeURIComponent(modelQuery) : ''}`, target: '_blank', rel: 'noopener' }, `Browse all models on ollama.com${q ? ` for “${modelQuery}”` : ''} ↗`),
    el('a', { class: 'browse', href: `https://huggingface.co/models?library=gguf${q && !hf ? '&search=' + encodeURIComponent(modelQuery) : ''}`, target: '_blank', rel: 'noopener' }, 'Browse GGUF models on Hugging Face ↗')].filter(Boolean));
}

// ---- Hugging Face ------------------------------------------------------------------------------
// Ollama runs GGUF models straight from Hugging Face (hf.co/owner/repo:QUANT). The service does
// the searching, since this page may only talk to Fleet-51 itself.
let hfFound = null; // { q, loading, results, error }
const hfQuants = new Map(); // repo → { loading, quants, error }
function hfName(q) {
  const s = q.trim().replace(/^ollama\s+(run|pull)\s+/i, '').replace(/^https?:\/\//i, '');
  const m = s.match(/^(?:www\.)?(?:huggingface\.co|hf\.co)\/([\w.-]+)\/([\w.-]+)[^:\s]*(?::([\w.-]+))?$/i);
  return m ? { repo: `${m[1]}/${m[2]}`, quant: m[3] || null } : null;
}
async function searchHf(q) {
  hfFound = { q, loading: true, results: [] };
  renderModelsDialog();
  try { hfFound = { q, results: await api(`/api/models/hf?q=${encodeURIComponent(q)}`) }; } catch (e) { hfFound = { q, results: [], error: e.message }; }
  renderModelsDialog();
}
async function loadQuants(repo) {
  if (hfQuants.get(repo)?.quants) { hfQuants.delete(repo); renderModelsDialog(); return; } // a second press folds it
  hfQuants.set(repo, { loading: true });
  renderModelsDialog();
  try { hfQuants.set(repo, { quants: (await api(`/api/models/hf/quants?repo=${encodeURIComponent(repo)}`)).quants }); } catch (e) { hfQuants.set(repo, { error: e.message }); }
  renderModelsDialog();
}
const count = (n) => n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : n >= 1e3 ? `${Math.round(n / 1e3)}k` : String(n);
// One Hugging Face repository, with its sizes (quantizations) to pick from once opened.
function hfRepoRow(repo, quant, info) {
  const st = hfQuants.get(repo);
  const name = `hf.co/${repo}${quant ? ':' + quant : ''}`;
  const sub = info ? `${count(info.downloads)} downloads · ${count(info.likes)} likes${info.task ? ' · ' + info.task : ''}` : 'From Hugging Face, no login needed. Ollama downloads its GGUF file; pick a size (smaller is faster, bigger is smarter).';
  const quants = st && st.quants ? el('div', { class: 'hf-quants' }, st.quants.map((q) => {
    const p = pulls.get(q.name);
    const ok = fits(q.bytes);
    const busy = p && !p.done;
    const done = installed.some((m) => m.name === q.name);
    return el('div', { class: 'q' }, el('b', { text: q.quant + (q.default ? ' · recommended' : '') }),
      done ? el('span', { class: 'muted', text: 'downloaded' })
        : busy ? el('button', { type: 'button', class: 'pill small', onclick: () => cancelDownload(q.name) }, `Cancel ${pct(p)}%`)
        : el('button', { type: 'button', class: 'pill small', disabled: !online || !ok, onclick: () => download(q.name, q.fit) }, !ok ? 'No disk space' : q.fit && q.fit.verdict === 'no' ? 'Download anyway' : 'Download'),
      el('span', { class: 'sub' }, ok ? fitBadge(q.fit) : null, ` ${gb(q.bytes)}${q.files > 1 ? ` in ${q.files} parts` : ''}${q.vision ? ' · sees images' : ''}${ok ? '' : ` · too big for the ${gb(freeBytes)} free on this disk`}`));
  })) : null;
  return el('div', { class: 'mrow hf-row' }, el('b', { text: repo }),
    quant ? el('button', { type: 'button', class: 'pill', disabled: !online, onclick: () => download(name) }, 'Download')
      : el('button', { type: 'button', class: 'pill', disabled: !online || (st && st.loading), onclick: () => loadQuants(repo) }, st && st.loading ? 'Loading…' : st && st.quants ? 'Hide sizes' : 'Choose size'),
    el('div', { class: 'sub' }, st && st.error ? `Failed: ${st.error}` : sub, ' ', el('a', { href: `https://huggingface.co/${repo}`, target: '_blank', rel: 'noopener' }, 'page ↗')),
    quants);
}
function hfSection() {
  const q = modelQuery;
  if (!q || hfName(q)) return null;
  const mine = hfFound && hfFound.q === q ? hfFound : null;
  return el('div', { class: 'model-list' }, el('h3', { text: 'Hugging Face' }), el('div', { class: 'muted', text: 'Public models only: no account or login needed.' }),
    !mine ? el('button', { type: 'button', class: 'pill', disabled: !online, onclick: () => searchHf(q) }, `Search Hugging Face for “${q}”`)
      : mine.loading ? el('div', { class: 'muted', text: 'Searching…' })
      : mine.error ? el('div', { class: 'muted', text: `Failed: ${mine.error}` })
      : mine.results.length ? mine.results.map((r) => hfRepoRow(r.repo, null, r))
      : el('div', { class: 'muted', text: `No GGUF models on Hugging Face match “${q}”.` }));
}

function setOnline(v) {
  online = v;
  $('#net').hidden = online;
  renderModelsDialog();
}

// ---- automations -------------------------------------------------------------------------
const TRIGGERS = ['once', 'hourly', 'daily', 'weekdays', 'weekly', 'monthly', 'annually', 'custom'];
const DAY = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
const MONTH = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
const two = (n) => String(n).padStart(2, '0');
const ymd = (d) => `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
function ordinal(n) {
  if (n % 100 >= 11 && n % 100 <= 13) return n + 'th';
  return n + ({ 1: 'st', 2: 'nd', 3: 'rd' }[n % 10] || 'th');
}
const cap = (s) => s[0].toUpperCase() + s.slice(1);
function listWords(xs) { return xs.length < 2 ? xs.join('') : xs.slice(0, -1).join(', ') + ' and ' + xs[xs.length - 1]; }

// What a schedule means, in words ("Every weekday at 08:30").
function describe(s) {
  const t = s.times[0] || '';
  const [, mm, dd] = (s.date || '2000-01-01').split('-').map(Number);
  switch (s.repeat) {
    case 'once': {
      const d = s.date ? new Date(s.date + 'T00:00') : new Date();
      return `Only one time on ${MONTH[d.getMonth()].slice(0, 3)} ${d.getDate()}, ${d.getFullYear()} at ${t}`;
    }
    case 'hourly': return `Every hour from ${two(s.from_hour ?? 9)}:${t.slice(3) || '00'} to ${two(s.to_hour ?? 17)}:${t.slice(3) || '00'}`;
    case 'daily': return `Every day at ${t}`;
    case 'weekdays': return `Every weekday at ${t}`;
    case 'weekly': return `Every week on ${listWords(s.days.map((d) => DAY[d]))} at ${t}`;
    case 'monthly': return `On the ${ordinal(dd)} of each month at ${t}`;
    case 'annually': return `Every ${MONTH[mm - 1]} ${dd} at ${t}`;
    case 'custom': return s.days.length && s.times.length ? `${s.days.length === 7 ? 'Every day' : listWords(s.days.map((d) => DAY[d].slice(0, 3)))} at ${listWords([...new Set(s.times)].sort())}` : 'Pick days and times';
  }
  return '';
}

let draft = null; // the automation being edited
// A new time an hour after the last one, so "Add time" never repeats a time.
function laterTime(t = '08:00') {
  const [h, m] = t.split(':').map(Number);
  return `${two((h + 1) % 24)}:${two(m || 0)}`;
}
function defaultSchedule(repeat, from) {
  const soon = new Date(Date.now() + 5 * 60000);
  soon.setMinutes(Math.ceil(soon.getMinutes() / 5) * 5);
  const time = (from && from.times[0]) || `${two(soon.getHours())}:${two(soon.getMinutes())}`;
  const s = { repeat, times: [time], date: null, days: [], from_hour: 9, to_hour: 17 };
  if (repeat === 'once') s.date = ymd(soon);
  if (repeat === 'weekly' || repeat === 'custom') s.days = [new Date().getDay()];
  if (repeat === 'monthly') s.date = '2000-01-01';
  if (repeat === 'annually') s.date = '2000-01-01';
  if (repeat === 'custom' && from) s.times = [...from.times];
  return s;
}

function openAuto(a, botId) {
  if (!bots.length) { toast('Create a bot first'); return; }
  draft = a ? JSON.parse(JSON.stringify(a)) : { id: null, bot: botId || current || bots[0].id, name: '', instructions: '', schedule: defaultSchedule('daily'), notify: true, enabled: true };
  if (!bots.some((b) => b.id === draft.bot)) draft.bot = bots[0].id;
  $('#auto-title').textContent = a ? 'Edit Automation' : 'New Automation';
  $('#auto-save').textContent = a ? 'Save' : 'Create';
  $('#auto-name').value = draft.name;
  $('#auto-text').value = draft.instructions;
  $('#auto-notify').checked = draft.notify;
  $('#auto-actions').hidden = !a;
  drawHistory();
  $('#trig-menu').hidden = true;
  drawAuto();
  if ($('#autos-dlg').open) $('#autos-dlg').close();
  $('#auto-dlg').showModal();
  $('#auto-name').focus();
}

function drawAuto() {
  const s = draft.schedule;
  $('#auto-bots').replaceChildren(...bots.map((b) => el('button', { type: 'button', role: 'radio', 'aria-checked': String(b.id === draft.bot), title: `${b.name} (${b.model || 'no model'})`, onclick: () => { draft.bot = b.id; drawAuto(); } }, avatar(b.shape, b.color, 40), el('span', { text: b.name }))));
  $('#trig-name').textContent = cap(s.repeat);
  $('#trig-desc').textContent = describe(s);
  const set = (k, v) => { s[k] = v; drawAuto(); };
  const time = (i = 0) => el('input', { type: 'time', value: s.times[i] || '', 'aria-label': 'Time', onchange: (e) => { s.times[i] = e.target.value; drawAuto(); } });
  const dayPick = (multi) => el('div', { class: 'days', role: 'group', 'aria-label': 'Days' }, DAY.map((name, d) => el('button', { type: 'button', 'aria-pressed': String(s.days.includes(d)), 'aria-label': name, title: name, onclick: () => {
    if (multi) set('days', s.days.includes(d) ? s.days.filter((x) => x !== d) : [...s.days, d].sort());
    else set('days', [d]);
  } }, name[0])));
  const [yy, mm, dd] = (s.date || '2000-01-01').split('-');
  const hourSel = (k, label) => el('label', {}, label, el('select', { onchange: (e) => set(k, Number(e.target.value)) }, Array.from({ length: 24 }, (_, h) => el('option', { value: h, selected: (s[k] ?? (k === 'from_hour' ? 9 : 17)) === h }, `${two(h)}:00`))));
  const parts = {
    once: () => [el('label', {}, 'Date', el('input', { type: 'date', value: s.date || '', min: ymd(new Date()), onchange: (e) => set('date', e.target.value) })), el('label', {}, 'Time', time())],
    hourly: () => [hourSel('from_hour', 'From'), hourSel('to_hour', 'to'), el('label', {}, 'at minute', el('input', { type: 'number', min: 0, max: 59, value: Number((s.times[0] || '00:00').slice(3)), onchange: (e) => set('times', [`00:${two(Math.min(59, Math.max(0, Number(e.target.value) || 0)))}`]) }))],
    daily: () => [el('label', {}, 'Time', time())],
    weekdays: () => [el('label', {}, 'Time', time())],
    weekly: () => [dayPick(true), el('label', {}, 'Time', time())],
    monthly: () => [el('label', {}, 'Day of the month', el('input', { type: 'number', min: 1, max: 31, value: Number(dd), onchange: (e) => set('date', `2000-01-${two(Math.min(31, Math.max(1, Number(e.target.value) || 1)))}`) })), el('label', {}, 'Time', time())],
    annually: () => [el('select', { 'aria-label': 'Month', onchange: (e) => set('date', `2000-${two(Number(e.target.value) + 1)}-${dd}`) }, MONTH.map((m, i) => el('option', { value: i, selected: i === Number(mm) - 1 }, m))),
      el('input', { type: 'number', min: 1, max: 31, value: Number(dd), 'aria-label': 'Day', onchange: (e) => set('date', `${yy}-${mm}-${two(Math.min(31, Math.max(1, Number(e.target.value) || 1)))}`) }), el('label', {}, 'Time', time())],
    custom: () => [dayPick(true), el('div', { class: 'times' }, s.times.map((t, i) => el('span', { class: 't' }, time(i), s.times.length > 1 ? el('button', { type: 'button', 'aria-label': 'Remove time', onclick: () => set('times', s.times.filter((_, j) => j !== i)) }, '×') : null)),
      el('button', { type: 'button', class: 'pill small', onclick: () => set('times', [...s.times, laterTime(s.times[s.times.length - 1])]) }, '+ Add time'))],
  };
  $('#trig-detail').replaceChildren(...parts[s.repeat]());
  $('#trig-menu').replaceChildren(el('div', { class: 'group', text: 'General' }), ...TRIGGERS.map((r) => {
    const preview = r === s.repeat ? s : defaultSchedule(r, s);
    return el('button', { type: 'button', role: 'option', 'aria-selected': String(r === s.repeat), onclick: () => { draft.schedule = r === s.repeat ? s : defaultSchedule(r, s); $('#trig-menu').hidden = true; drawAuto(); } },
      clockIcon(), el('span', {}, el('b', { text: r === 'custom' ? 'Custom' : cap(r) }), el('span', { class: 'sub', text: r === 'hourly' && r !== s.repeat ? 'Every hour within chosen hours' : r === 'custom' && r !== s.repeat ? 'Pick days and several times' : describe(preview) })));
  }));
  validAuto();
}
function clockIcon() {
  const t = document.createElement('template');
  t.innerHTML = '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><circle cx="12" cy="12" r="8.5" fill="none" stroke="currentColor" stroke-width="2"/><path d="M12 7.5V12l3 2" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg>';
  return t.content.firstChild;
}
function drawHistory() {
  const a = draft && draft.id && autos.find((x) => x.id === draft.id);
  const runs = (a && a.history) || [];
  $('#auto-history-wrap').hidden = !a;
  if (!a) return;
  $('#auto-clear-history').hidden = !runs.length;
  $('#auto-history').replaceChildren(...(runs.length ? runs.map((r) => el('div', { class: 'hrow' },
    el('span', { class: 'when' }, el('b', { class: r.ok ? '' : 'failed', text: r.ok ? 'Done' : 'Failed' }), ' · ' + whenText(r.at)),
    el('button', { type: 'button', 'aria-label': 'Delete this run', title: 'Delete this run', onclick: () => deleteRuns(a.id, r.id) }, '×'),
    el('details', {}, el('summary', { text: r.result.replace(/\s+/g, ' ').slice(0, 140) || '(no reply)' }), el('div', { class: 'full' }, markdown(r.result))))) : [el('div', { class: 'muted', text: 'No runs yet.' })]));
}
async function deleteRuns(id, run) {
  try { await api(`/api/automations/${id}/history/delete`, run ? { run } : {}); } catch (e) { toast(e.message); }
}
function validAuto() {
  $('#auto-save').disabled = !$('#auto-name').value.trim() || !$('#auto-text').value.trim();
}
async function saveAuto() {
  draft.name = $('#auto-name').value.trim();
  draft.instructions = $('#auto-text').value.trim();
  draft.notify = $('#auto-notify').checked;
  const body = { bot: draft.bot, name: draft.name, instructions: draft.instructions, schedule: draft.schedule, notify: draft.notify, enabled: draft.id ? draft.enabled : true };
  try {
    await api(draft.id ? `/api/automations/${draft.id}` : '/api/automations', body);
    $('#auto-dlg').close();
    autos = await api('/api/automations');
    openAutos();
  } catch (e) { toast(e.message); }
}
function whenText(ms) {
  const d = new Date(ms);
  const today = new Date();
  const tomorrow = new Date(Date.now() + 86400000);
  const hm = `${two(d.getHours())}:${two(d.getMinutes())}`;
  if (d.toDateString() === today.toDateString()) return `today at ${hm}`;
  if (d.toDateString() === tomorrow.toDateString()) return `tomorrow at ${hm}`;
  return `${DAY[d.getDay()].slice(0, 3)} ${d.getDate()} ${MONTH[d.getMonth()].slice(0, 3)} at ${hm}`;
}
function openAutos() {
  $('#autos-dlg').open || $('#autos-dlg').showModal();
  renderAutos();
}
function renderAutos() {
  if (!$('#autos-dlg').open) return;
  if (!autos.length) {
    $('#autos-body').replaceChildren(el('div', { class: 'autos-empty' }, el('div', { class: 'bolt' }, clockIcon()), el('div', { text: 'Have a bot do something on a schedule: a morning summary, a daily code check, a weekly report.' }), el('button', { type: 'button', class: 'pill primary', onclick: () => openAuto(null) }, 'New automation')));
    return;
  }
  $('#autos-body').replaceChildren(...autos.map((a) => {
    const b = bots.find((x) => x.id === a.bot);
    const toggle = el('input', { type: 'checkbox', class: 'switch', 'aria-label': `${a.name} on`, checked: a.enabled, onclick: (e) => e.stopPropagation(), onchange: async (e) => {
      try { await api(`/api/automations/${a.id}`, { ...a, enabled: e.target.checked }); } catch (err) { toast(err.message); e.target.checked = !e.target.checked; }
    } });
    const last = a.last_status === 'running' ? 'Running now…' : a.last_status ? `Last run ${a.last_status === 'done' ? 'done' : 'failed'}${a.last_result ? ': ' + a.last_result : ''}` : '';
    return el('div', { class: 'arow', role: 'button', tabindex: 0, onclick: () => openAuto(a), onkeydown: (e) => { if (e.key === 'Enter') openAuto(a); } },
      el('span', { class: 'avatar' }, b ? avatar(b.shape, b.color, 40) : null),
      el('b', { text: a.name }),
      toggle,
      el('span', { class: 'sub', text: `${b ? b.name + ' · ' : ''}${describe(a.schedule)}${a.enabled && a.next_run ? ' · next ' + whenText(a.next_run) : a.enabled ? '' : ' · off'}` }),
      last ? el('span', { class: 'last' + (a.last_status === 'failed' ? ' failed' : ''), text: last }) : null);
  }));
}

// ---- teams -------------------------------------------------------------------------------------
// Bots that work on a goal together by themselves, taking turns in a shared chat.
let teamDraft = null; // { members: [bot ids in speaking order] }
let teamOpen = null; // id of the team shown in the team chat
const teamBot = (id) => bots.find((b) => b.id === id);
function faces(ids, size) { return ids.map(teamBot).filter(Boolean).slice(0, 4).map((b) => avatar(b.shape, b.color, size)); }
const TEAM_STATUS = { idle: 'Not started', running: 'Working', done: 'Done', stopped: 'Stopped' };

function openTeams() {
  $('#teams-dlg').open || $('#teams-dlg').showModal();
  renderTeams();
}
function renderTeams() {
  if (!$('#teams-dlg').open) return;
  if (!teams.length) {
    $('#teams-body').replaceChildren(el('div', { class: 'autos-empty' }, el('div', { text: 'Put a few bots in a team, give them a goal, and they work on it together by themselves: one plans, another writes, another checks.' }), el('button', { type: 'button', class: 'pill primary', onclick: () => openNewTeam() }, 'New team')));
    return;
  }
  $('#teams-body').replaceChildren(...[...teams].sort((a, b) => b.updated - a.updated).map((t) => {
    const last = [...t.messages].reverse().find((m) => m.from !== 'system');
    const who = t.current && teamBot(t.current);
    return el('div', { class: 'arow team-row', role: 'button', tabindex: 0, onclick: () => openTeam(t.id), onkeydown: (e) => { if (e.key === 'Enter') openTeam(t.id); } },
      el('span', { class: 'faces' }, faces(t.members, 40)),
      el('b', { text: t.name }),
      el('span', { class: 'team-status' + (t.status === 'running' ? ' running' : ''), text: TEAM_STATUS[t.status] || t.status }),
      el('span', { class: 'sub', text: t.members.map((m) => teamBot(m)?.name).filter(Boolean).join(', ') }),
      el('span', { class: 'last', text: who ? `${who.name} is working…` : last ? `${last.name}: ${last.text.replace(/\s+/g, ' ').slice(0, 120)}` : t.goal.slice(0, 120) }));
  }));
}

function openNewTeam(withBot) {
  if (bots.length < 2) { toast('A team needs at least two bots. Create another bot first.'); return; }
  const first = withBot || current;
  teamDraft = { members: bots.filter((b) => b.id === first).map((b) => b.id) };
  $('#team-name').value = '';
  $('#team-goal').value = '';
  $('#team-turns').value = '12';
  drawNewTeam();
  if ($('#teams-dlg').open) $('#teams-dlg').close();
  $('#team-new-dlg').showModal();
  $('#team-name').focus();
}
function drawNewTeam() {
  const m = teamDraft.members;
  $('#team-bots').replaceChildren(...bots.map((b) => {
    const i = m.indexOf(b.id);
    return el('button', { type: 'button', 'aria-pressed': String(i >= 0), title: `${b.name} (${b.model || 'no model'})`, onclick: () => {
      teamDraft.members = i >= 0 ? m.filter((x) => x !== b.id) : m.length >= 6 ? m : [...m, b.id];
      if (i < 0 && m.length >= 6) toast('A team has at most 6 bots');
      drawNewTeam();
    } }, avatar(b.shape, b.color, 40), el('span', { text: b.name }), el('span', { class: 'order', text: i >= 0 ? `${i + 1}${i === 0 ? ' · first' : ''}` : '' }));
  }));
  $('#team-count').textContent = m.length ? `· ${m.length} picked, they speak in this order` : '· pick 2 to 6';
  const warn = teamWarning(m);
  $('#team-warn').hidden = !warn;
  $('#team-warn').textContent = warn || '';
  validTeam();
}
// Big models make teams slow or stuck: say so before starting. A model too big for this computer
// is the worst; several different big models also have to take turns being loaded.
function teamWarning(ids) {
  const members = ids.map(teamBot).filter(Boolean);
  const heavy = members.filter((b) => { const f = modelInfo(b.model)?.fit; return f && (f.verdict === 'no' || f.verdict === 'tight'); });
  if (heavy.length) return `${listWords(heavy.map((b) => `${b.name} (${b.model})`))}: ${heavy.length === 1 ? 'its model is' : 'their models are'} too big for this computer's free memory, so ${heavy.length === 1 ? 'its' : 'their'} turns may crawl or fail. A smaller model works better in a team.`;
  const models = [...new Set(members.map((b) => b.model).filter(Boolean))];
  const total = models.reduce((n, name) => n + (modelInfo(name)?.fit?.need_bytes || modelInfo(name)?.size || 0), 0);
  const room = hardware ? (hardware.ram_available ?? hardware.ram_total) + (hardware.gpus || []).reduce((n, g) => n + g.vram_free, 0) : null;
  if (models.length > 1 && room && total > room) return `These bots use ${models.length} different models that don't all fit in memory at once (about ${gb(total)} together), so each turn may have to load its model again, which is slow. Bots on the same model take turns much faster.`;
  return '';
}
function validTeam() {
  $('#team-create').disabled = !teamDraft || teamDraft.members.length < 2 || !$('#team-name').value.trim() || !$('#team-goal').value.trim();
}
async function createTeam() {
  const body = { name: $('#team-name').value.trim(), goal: $('#team-goal').value.trim(), members: teamDraft.members, max_turns: Number($('#team-turns').value) };
  try {
    const t = await api('/api/teams', body);
    teams = teams.filter((x) => x.id !== t.id).concat(t);
    $('#team-new-dlg').close();
    openTeam(t.id);
  } catch (e) { toast(e.message); }
}

function openTeam(id) {
  teamOpen = id;
  if ($('#teams-dlg').open) $('#teams-dlg').close();
  $('#team-msgs').replaceChildren();
  $('#team-dlg').open || $('#team-dlg').showModal();
  renderTeamView(true);
  $('#team-input').focus();
}
function renderTeamView(force) {
  const t = teams.find((x) => x.id === teamOpen);
  if (!$('#team-dlg').open) return;
  if (!t) { $('#team-dlg').close(); return; }
  $('#team-faces').replaceChildren(...faces(t.members, 28));
  $('#team-title').textContent = t.name;
  const st = $('#team-status');
  st.textContent = TEAM_STATUS[t.status] || t.status;
  st.className = 'team-status' + (t.status === 'running' ? ' running' : '');
  $('#team-goal-view').textContent = `Goal: ${t.goal}\n${t.members.map((m) => teamBot(m)?.name).filter(Boolean).join(' → ')} · ${t.turns} of ${t.max_turns} turns`;
  const tg = $('#team-toggle');
  tg.textContent = t.status === 'running' ? 'Stop' : t.status === 'idle' ? 'Start' : 'Continue';
  tg.title = t.status === 'running' ? 'Stop now: the bot that is speaking is interrupted, and gets its turn again when you continue' : `Let them work for up to ${t.max_turns} more turns`;
  const box = $('#team-msgs');
  const atEnd = force || box.scrollHeight - box.scrollTop - box.clientHeight < 120;
  const msgs = t.messages.map((m) => {
    if (m.from === 'system') return el('div', { class: 'm-sys', text: m.text });
    if (m.from === 'you') return el('div', { class: 't-msg you' }, el('div', { class: 'm-user', text: m.text }));
    const b = teamBot(m.from);
    return el('div', { class: 't-msg' }, el('span', { class: 'avatar' }, b ? avatar(b.shape, b.color, 30) : null),
      el('span', { class: 'who' }, m.name, el('span', { class: 'when', text: whenText(m.at) })),
      el('div', { class: 'm-bot' }, markdown(m.text)));
  });
  const who = t.current && teamBot(t.current);
  if (who) msgs.push(el('div', { class: 't-msg' }, el('span', { class: 'avatar' }, avatar(who.shape, who.color, 30)), el('span', { class: 'who', text: `${who.name} is working…` }), el('div', { class: 'working', id: 'team-working' }, ...workingView(progress.get(who.id)).filter(Boolean))));
  if (!msgs.length) msgs.push(el('div', { class: 'hello' }, el('div', { text: t.status === 'idle' ? 'Press Start and the team gets to work.' : 'Starting…' })));
  box.replaceChildren(...msgs);
  if (atEnd) box.scrollTop = box.scrollHeight;
}
async function teamSay() {
  const text = $('#team-input').value.trim();
  if (!text || !teamOpen) return;
  $('#team-input').value = '';
  try { await api(`/api/teams/${teamOpen}/say`, { text }); } catch (e) { toast(e.message); $('#team-input').value = text; }
}
async function teamToggle() {
  const t = teams.find((x) => x.id === teamOpen);
  if (!t) return;
  try { await api(`/api/teams/${t.id}/${t.status === 'running' ? 'stop' : 'start'}`, {}); } catch (e) { toast(e.message); }
}
async function teamDelete() {
  const t = teams.find((x) => x.id === teamOpen);
  if (!t || !confirm(`Delete the team "${t.name}" and its chat? The bots, their own chats and their files stay.`)) return;
  try { await api(`/api/teams/${t.id}/delete`, {}); teams = teams.filter((x) => x.id !== t.id); $('#team-dlg').close(); openTeams(); } catch (e) { toast(e.message); }
}

// The first model is small so setup is quick; once it works, offer a smarter one that fits.
const UPGRADE = 'qwen3:4b';
let upgradeFor = null; // bot to switch once the download finishes
function renderUpgrade() {
  const b = bot();
  const have = installed.some((m) => m.name === UPGRADE);
  const p = pulls.get(UPGRADE);
  const size = (suggested.find((s) => s.name === UPGRADE) || {}).bytes;
  const show = b && b.model === defaultModel && !have && (memoryGb == null || memoryGb >= 8) && fits(size) && !store.get('upgrade-dismissed', false) && runtime.state === 'ready' && installed.length > 0;
  $('#upgrade-tip').hidden = !show;
  if (!show) return;
  const busy = p && !p.done;
  $('#upgrade-text').textContent = busy ? `Downloading ${UPGRADE}… ${pct(p)}%` : `Want smarter answers, especially for files and code? ${UPGRADE} (2.5 GB) is a big step up from ${defaultModel}${memoryGb ? ` and fits your computer's ${memoryGb} GB of memory` : ''}.`;
  $('#upgrade-yes').hidden = busy;
}
async function maybeSwitchAfterUpgrade(p) {
  if (p.name !== UPGRADE || !p.done || p.error || !upgradeFor) return;
  const b = bots.find((x) => x.id === upgradeFor);
  upgradeFor = null;
  if (b && b.model === defaultModel) {
    try { Object.assign(b, await api(`/api/bots/${b.id}/model`, { model: UPGRADE })); renderModelSelect(); toast(`${b.name} now uses ${UPGRADE}`); } catch (e) { toast(e.message); }
  }
}

// ---- first-run setup -------------------------------------------------------------------
// The first models offered, recommended first; the user picks one (or skips and picks later).
const FIRST_CHOICES = ['qwen3:1.7b', 'qwen2.5-coder:1.5b', 'qwen3:0.6b'];
function renderSetup() {
  const ready = runtime.state === 'ready';
  const needModel = ready && !installed.length;
  const show = !ready || (needModel && !store.get('setup-skipped', false));
  $('#setup').hidden = !show;
  renderNoModel();
  if (!show) return;
  $('#setup-avatar').replaceChildren(el('img', { src: '/icon.svg', alt: '', width: 96, height: 96 }));
  const eng = $('#step-engine');
  eng.classList.toggle('done', ready);
  eng.classList.toggle('fail', runtime.state === 'failed');
  const sub = { checking: 'Looking for Ollama…', downloading: `Downloading Ollama ${runtime.total ? Math.round(runtime.completed / 1e6) + ' of ' + Math.round(runtime.total / 1e6) + ' MB' : ''}`, starting: 'Starting Ollama (the first start can take a minute or two)…', ready: runtime.source === 'system' ? 'Using the Ollama already on this computer' : 'Ready', failed: runtime.message }[runtime.state] || '';
  $('#engine-sub').textContent = sub;
  $('#engine-bar').style.width = runtime.state === 'downloading' && runtime.total ? `${(runtime.completed * 100) / runtime.total}%` : ready ? '100%' : '0%';
  $('#setup-retry').hidden = runtime.state !== 'failed';
  const active = [...pulls.values()].find((p) => !p.done);
  const failed = [...pulls.values()].filter((p) => p.done && p.error && p.error !== 'cancelled').pop();
  const mod = $('#step-model');
  mod.classList.toggle('done', installed.length > 0);
  mod.classList.toggle('fail', !active && !!failed);
  const free = freeBytes != null ? ` ${gb(freeBytes)} is free on this computer.` : '';
  $('#model-sub').textContent = !ready ? 'Once the engine is ready, choose which model to download.'
    : active ? `${active.name} · ${active.status}${active.total ? ' · ' + pct(active) + '%' : ''}`
    : `${failed ? `${failed.name}: ${failed.error} ` : ''}Choose a model to download.${free}`;
  $('#model-bar').parentElement.hidden = !active;
  $('#model-cancel').hidden = !active;
  $('#model-cancel').onclick = () => active && cancelDownload(active.name);
  $('#model-bar').style.width = active ? `${pct(active)}%` : '0%';
  const choices = ready && !active ? FIRST_CHOICES.map((n) => suggested.find((s) => s.name === n)).filter(Boolean) : [];
  $('#model-choices').replaceChildren(...choices.map((s, i) => {
    const ok = fits(s.bytes);
    return el('button', { type: 'button', class: 'choice', disabled: !ok || !online, onclick: () => download(s.name) },
      el('b', { text: `${s.name}${i === 0 ? ' · recommended' : ''}` }),
      el('span', { class: 'sub', text: ok ? `${s.size} · ${s.note}` : `${s.size} · too big for the free space here` }));
  }));
  // Always a way out: skip now, choose (or keep downloading) a model later in Models.
  $('#setup-skip').hidden = false;
}
// After skipping setup without a model: a reminder above the chat, with the way to get one.
function renderNoModel() {
  $('#nomodel-tip').hidden = !(!installed.length && store.get('setup-skipped', false));
}

// ---- live updates ----------------------------------------------------------------------
async function refresh() {
  bots = await api('/api/bots');
  renderBots();
  if (!bot() && bots.length) select(bots[0].id, false);
  else renderHead();
}
function onState(s) {
  const b = bots.find((x) => x.id === s.id);
  if (!s.profile || s.archived) { if (b && s.archived) refresh(); return; }
  const next = { id: s.id, name: s.profile.name, shape: s.profile.shape, color: s.profile.color, model: s.model, think: s.think, run_code: s.run_code, folder: s.cwd, status: s.status, preview: s.last_text, pending: s.pending.length, updated: s.updated, created: s.created };
  if (b) Object.assign(b, next); else bots.push(next);
  if (s.status !== 'working' && !s.pending.length) progress.delete(s.id);
  renderBots();
  if (s.id === current) { updateTyping(); renderThink(); renderCode(); if (b && b.model !== next.model) renderModelSelect(); }
}

// Older versions installed a caching service worker that could show the old interface.
if ('serviceWorker' in navigator) navigator.serviceWorker.getRegistrations().then((rs) => rs.forEach((r) => r.unregister())).catch(() => {});
if (window.caches) caches.keys().then((ks) => ks.forEach((k) => caches.delete(k))).catch(() => {});

// The engine's state from the service (the live stream only reports changes, which can be missed).
async function syncRuntime() {
  try {
    const r = await api('/api/runtime');
    const was = runtime.state;
    runtime = r.runtime;
    renderSetup();
    if (runtime.state === 'ready' && was !== 'ready') loadModels();
    return r;
  } catch { return null; }
}
// While setup is showing, keep checking, so it can never wait on a message it missed.
setInterval(() => { if (token && !$('#setup').hidden) syncRuntime(); }, 3000);

async function boot() {
  if (!token) return showGate();
  try {
    const r = await api('/api/runtime');
    runtime = r.runtime;
    build = r.build;
    engine = { version: r.version, ollama: r.ollama_version, older: !!r.ollama_older, tested: r.ollama_tested, log: r.ollama_log };
    defaultModel = r.default_model;
    setOnline(r.online !== false);
    memoryGb = r.memory_gb;
    sandbox = !!r.sandbox;
    canRunCode = r.run_code ?? sandbox;
    autos = await api('/api/automations');
    teams = await api('/api/teams').catch(() => []);
    await loadModels();
    await refresh();
  } catch { return; }
  if (current && bot()) select(current, false);
  const es = new EventSource(`/api/stream?token=${encodeURIComponent(token)}`);
  es.onmessage = (m) => {
    const msg = JSON.parse(m.data);
    if (msg.kind === 'event') { if (msg.session === current) { render(msg.event); } return; }
    if (msg.kind === 'runtime') { runtime = msg; renderSetup(); if (msg.state === 'ready') loadModels(); return; }
    if (msg.kind === 'progress') {
      progress.set(msg.session, msg);
      if (msg.session === current) updateTyping();
      const t = teamOpen && teams.find((x) => x.id === teamOpen);
      const w = $('#team-working');
      if (t && t.current === msg.session && w) w.replaceChildren(...workingView(msg).filter(Boolean));
      return;
    }
    if (msg.kind === 'pull') {
      pulls.set(msg.name, msg);
      renderTray();
      if (msg.done) maybeSwitchAfterUpgrade(msg);
      if (msg.done) { loadModels(); if (msg.error && msg.error !== 'cancelled') toast(`${msg.name}: ${msg.error}`); }
      renderSetup(); renderModelSelect(); renderModelsDialog();
      return;
    }
    if (msg.kind === 'state') { onState(msg); return; }
    if (msg.kind === 'teams') { teams = msg.teams; renderTeams(); renderTeamView(); return; }
    if (msg.kind === 'automations') { autos = msg.automations; renderAutos(); if ($('#auto-dlg').open) drawHistory(); return; }
    if (msg.kind === 'notice') { toast(`${msg.title}: ${msg.body.slice(0, 120)}`); return; }
    if (msg.kind === 'network') setOnline(msg.online);
  };
  es.onopen = () => {
    // After an update the new service takes over on the same address: load its interface.
    // Otherwise catch up on the engine's state: it may have changed before this stream opened.
    syncRuntime().then((r) => { if (r && build && r.build && r.build !== build) location.reload(); });
    refresh().catch(() => {}); if (current) api(`/api/bots/${current}/messages?since=${lastSeq}`).then((evs) => evs.forEach(render)).catch(() => {}); };
}

// ---- wiring -----------------------------------------------------------------------------------
$('#composer').addEventListener('submit', send);
$('#btn-attach').onclick = () => $('#file-input').click();
$('#file-input').onchange = (e) => { addFiles([...e.target.files]); e.target.value = ''; };
{
  let depth = 0;
  const chat = $('#chat');
  const hasFiles = (e) => [...(e.dataTransfer?.types || [])].includes('Files');
  chat.addEventListener('dragenter', (e) => { if (!hasFiles(e) || !bot()) return; e.preventDefault(); depth++; $('#drop').hidden = false; });
  chat.addEventListener('dragover', (e) => { if (hasFiles(e) && bot()) e.preventDefault(); });
  chat.addEventListener('dragleave', () => { if (--depth <= 0) { depth = 0; $('#drop').hidden = true; } });
  chat.addEventListener('drop', (e) => { if (!hasFiles(e)) return; e.preventDefault(); depth = 0; $('#drop').hidden = true; addFiles([...e.dataTransfer.files]); });
}
$('#input').addEventListener('paste', (e) => { const fs = [...(e.clipboardData?.files || [])]; if (fs.length) { e.preventDefault(); addFiles(fs); } });
$('#input').addEventListener('input', autosize);
$('#input').addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); $('#composer').requestSubmit(); } });
$('#btn-new').onclick = openNewBot;
$('#btn-new-empty').onclick = openNewBot;
$('#nb-name').addEventListener('keydown', (e) => { if (e.key === 'Enter') createBot(e); });
$('#nb-create').addEventListener('click', createBot);
$('#btn-search').onclick = () => { const w = $('#search-wrap'); w.hidden = !w.hidden; if (!w.hidden) $('#search').focus(); else { $('#search').value = ''; renderBots(); } };
$('#search').oninput = renderBots;
$('#btn-models').onclick = () => { modelQuery = ''; modelFind.value = ''; $('#models-dlg').showModal(); renderModelsDialog(); modelFind.focus(); loadModels().then(renderModelsDialog); };
$('#btn-autos').onclick = openAutos;
$('#btn-teams').onclick = openTeams;
$('#teams-new').onclick = () => openNewTeam();
$('#menu-team').onclick = () => { const b = bot(); openNewTeam(b && b.id); };
$('#team-name').oninput = validTeam;
$('#team-goal').oninput = validTeam;
$('#team-create').onclick = createTeam;
$('#team-send').onclick = teamSay;
$('#team-input').addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); teamSay(); } });
$('#team-toggle').onclick = teamToggle;
$('#team-delete').onclick = teamDelete;
$('#team-dlg').addEventListener('close', () => { teamOpen = null; });
$('#upgrade-yes').onclick = () => { const b = bot(); upgradeFor = b ? b.id : null; download(UPGRADE).then(renderUpgrade); };
$('#upgrade-no').onclick = () => { store.set('upgrade-dismissed', true); renderUpgrade(); };
$('#autos-new').onclick = () => openAuto(null);
$('#menu-auto').onclick = () => { const b = bot(); if (b) openAuto(null, b.id); };
$('#auto-name').oninput = validAuto;
$('#auto-text').oninput = validAuto;
$('#auto-save').onclick = saveAuto;
$('#auto-trigger').onclick = () => { $('#trig-menu').hidden = !$('#trig-menu').hidden; };
$('#auto-dlg').addEventListener('click', (e) => { if (!e.target.closest('.trigger-wrap')) $('#trig-menu').hidden = true; });
$('#auto-run').onclick = async () => { try { await api(`/api/automations/${draft.id}/run`, {}); $('#auto-dlg').close(); toast(`${draft.name} is running`); select(draft.bot); } catch (e) { toast(e.message); } };
$('#auto-clear-history').onclick = () => { if (draft && draft.id && confirm('Delete every past run of this automation?')) deleteRuns(draft.id); };
$('#auto-delete').onclick = async () => {
  if (!confirm(`Delete the automation "${draft.name}"?`)) return;
  try { await api(`/api/automations/${draft.id}/delete`, {}); $('#auto-dlg').close(); autos = await api('/api/automations'); openAutos(); } catch (e) { toast(e.message); }
};
$('#btn-back').onclick = () => document.getElementById('app').classList.remove('in-chat');
$('#btn-menu').onclick = () => { $('#menu').hidden = !$('#menu').hidden; };
document.addEventListener('click', (e) => { if (!e.target.closest('#btn-menu') && (!e.target.closest('#menu') || e.target.closest('#menu button'))) $('#menu').hidden = true; });
$('#btn-code').onclick = toggleCode;
$('#btn-stop').onclick = stopReply;
$('#dl-tray').onclick = () => $('#btn-models').click();
$('#btn-think').onclick = async () => {
  const b = bot();
  if (!b) return;
  try { Object.assign(b, await api(`/api/bots/${b.id}/think`, { think: !b.think })); renderThink(); } catch (e) { toast(e.message); }
};
$('#menu-window').onclick = () => { const b = bot(); if (b) window.open(`/?bot=${encodeURIComponent(b.id)}`, '_blank'); };
$('#menu-folder').onclick = () => reveal();
$('#menu-delete').onclick = () => deleteBot(bot());
$('#menu-clear').onclick = () => clearChat(bot());
$('#ctx-window').onclick = () => { if (ctxBot) window.open(`/?bot=${encodeURIComponent(ctxBot.id)}`, '_blank'); };
$('#ctx-auto').onclick = () => { if (ctxBot) openAuto(null, ctxBot.id); };
$('#ctx-folder').onclick = () => { if (ctxBot) api(`/api/bots/${ctxBot.id}/reveal`, {}).catch((e) => toast(e.message)); };
$('#ctx-clear').onclick = () => clearChat(ctxBot);
$('#ctx-delete').onclick = () => deleteBot(ctxBot);
document.addEventListener('click', (e) => { if (!e.target.closest('#ctx') || e.target.closest('#ctx button')) $('#ctx').hidden = true; });
document.addEventListener('keydown', (e) => { if (e.key === 'Escape') $('#ctx').hidden = true; });
window.addEventListener('blur', () => { $('#ctx').hidden = true; });
$('#model-select').onchange = async (e) => {
  const b = bot();
  const v = e.target.value;
  if (v === '__more') { renderModelSelect(); $('#btn-models').click(); return; }
  if (!b || v === b.model) return;
  try { Object.assign(b, await api(`/api/bots/${b.id}/model`, { model: v })); renderModelSelect(); } catch (err) { toast(err.message); renderModelSelect(); }
};
$('#setup-retry').onclick = () => api('/api/runtime/retry', {}).catch(() => {});
$('#setup-skip').onclick = () => { store.set('setup-skipped', true); renderSetup(); $('#btn-models').click(); };
$('#nomodel-open').onclick = () => $('#btn-models').click();
document.addEventListener('keydown', (e) => { if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'n' && !e.shiftKey) { e.preventDefault(); openNewBot(); } });
boot();
