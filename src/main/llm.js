/**
 * 统一的对话请求出口。
 *
 * 规则：**一律走流式**（stream: true）。
 * 原因：有些 OpenAI 兼容网关/服务商明确不支持非流式请求，会直接返回
 *   HTTP 400 · 11101 Non-stream chat request is currently not supported
 * 所以哪怕是「只要一段完整文本」的场景（连通性测试、编排规划、复核判定），
 * 也发流式请求，再把分片拼起来用。
 *
 * 另：个别服务商忽略 stream 参数、直接返回整包 JSON，这里也兼容。
 */

/**
 * 规范接口地址：去首尾空白、末尾斜杠、多余的 /chat/completions（用户直接粘了
 * 完整端点），没有协议头的补上 https://。
 *
 * **必须保留 /v1**：OpenAI 约定 base_url 里带版本段（https://api.openai.com/v1），
 * tokenlink 这类内网网关只有 /openapi/v1/chat/completions 这一条路由 —— 以前
 * 把 /v1 剥掉再拼裸路径，这种网关无论怎么填都是 404 page not found
 * （2026-12-04 实测，详见 CHANGELOG 1.15.2）。
 */
function normalizeBaseUrl(base) {
  let u = String(base || '').trim().replace(/\/+$/, '');
  u = u.replace(/\/chat\/completions$/, '');
  if (u && !/^https?:\/\//i.test(u)) u = 'https://' + u;
  return u;
}

/**
 * chat/completions 的候选地址，按优先级排序。
 *
 * base 末尾已经带版本段（/v1、/api/v1 这类）→ 只试 base + /chat/completions；
 * 没带 → 先按用户填的原样试，404 再补 /v1 重试一次（「写不写 /v1 都能用」
 * 这句承诺由重试兑现，而不是靠猜用户的心思把地址改掉）。
 */
function chatUrls(root) {
  const list = [root + '/chat/completions'];
  if (!/\/v\d+$/.test(root)) list.push(root + '/v1/chat/completions');
  return list;
}

/**
 * 发一次请求并收集完整文本。
 *
 * ★ 超时语义（2026-12-04 改）：timeoutMs 是「多久没收到新数据」的**空闲超时**，
 * 不是「整个请求最多跑多久」。因为 hy4 这类推理模型会先吐几十秒
 * reasoning_content（实测 1027 片 / 26.6 秒）才吐第一个 content —— 按总时长
 * 掐断的话，模型明明一直在往外吐字，请求却被自己 abort 掉，界面显示「已停止」，
 * 看起来就是「请求总是自己中断」。只要分片不断，空闲计时就一直被重置。
 * 另设 maxDurationMs 总上限（默认 10 分钟），专治服务端只发心跳不结束的情况。
 *
 * 超时与「用户主动停止」分开报：timedOut 有值时不是 aborted，界面不许显示「已停止」。
 *
 * @returns {Promise<{ok:boolean, text?:string, error?:string, status?:number, raw?:string,
 *   aborted?:boolean, timedOut?:'idle'|'total'}>}
 */
async function collectChat({
  baseUrl,
  apiKey,
  model,
  messages,
  temperature = 0.7,
  maxTokens,
  timeoutMs = 60000,
  maxDurationMs = 600000,
  signal,
  onDelta,
  onReasoning
} = {}) {
  const root = normalizeBaseUrl(baseUrl);
  if (!root) return { ok: false, error: '接口地址为空' };
  if (!model) return { ok: false, error: '模型名为空' };
  if (!apiKey) return { ok: false, error: 'API Key 为空' };

  const ctrl = new AbortController();
  let idleTimer = null;
  let hardTimer = null;
  let timedOut = null;                 // 'idle' | 'total'，用来区分超时与用户停止
  const stopTimers = () => {
    if (idleTimer) clearTimeout(idleTimer);
    if (hardTimer) clearTimeout(hardTimer);
    idleTimer = null;
    hardTimer = null;
  };
  // 每收到任意数据（含思维链 / 心跳 / 注释行）都重置空闲计时
  const touch = () => {
    if (timeoutMs <= 0 || timedOut) return;
    if (idleTimer) clearTimeout(idleTimer);
    idleTimer = setTimeout(() => {
      timedOut = 'idle';
      try { ctrl.abort(); } catch (e) { /* ignore */ }
    }, timeoutMs);
  };
  if (maxDurationMs > 0) {
    hardTimer = setTimeout(() => {
      timedOut = 'total';
      try { ctrl.abort(); } catch (e) { /* ignore */ }
    }, maxDurationMs);
  }
  touch();                            // 连接阶段也布防：连不上/不回响应头照样超时

  if (signal && typeof signal.addEventListener === 'function') {
    const onAbort = () => { try { ctrl.abort(); } catch (e) { /* ignore */ } };
    if (signal.aborted) onAbort();
    else signal.addEventListener('abort', onAbort);
  }

  const abortResult = () => {
    if (timedOut) {
      return {
        ok: false,
        timedOut,
        error: timedOut === 'total'
          ? `请求超过总时长上限（${Math.round(maxDurationMs / 1000)} 秒）`
          : `请求超时：${Math.round(timeoutMs / 1000)} 秒没有收到新数据`
      };
    }
    return { ok: false, aborted: true, error: '已中断' };
  };

  const body = {
    model,
    messages,
    temperature,
    stream: true           // ← 默认流式，别再改回 false
  };
  if (typeof maxTokens === 'number' && maxTokens > 0) body.max_tokens = maxTokens;

  // 候选地址逐个试：404（page not found = 路由不存在，不是鉴权/参数问题）
  // 才换下一个；其余状态码都是服务端的真实答复，直接交给后面处理。
  const urls = chatUrls(root);
  const fetchInit = {
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      Accept: 'text/event-stream, application/json',
      Authorization: `Bearer ${apiKey}`
    },
    body: JSON.stringify(body),
    signal: ctrl.signal
  };
  // 整个请求（连 404 重试、读响应体）都在一个 try 里，finally 统一清计时器：
  // 以前 clearTimeout 只在内层 SSE 的 finally 里，404 重试路径直接 return 时
  // 那个 60 秒定时器会一直挂在事件循环上。
  try {
    let res = null;
    for (let i = 0; i < urls.length; i++) {
      touch();
      const r = await fetch(urls[i], fetchInit);
      touch();                         // 响应头到了也算「活着」
      if (r.status === 404 && i < urls.length - 1) {
        try { if (r.body && typeof r.body.cancel === 'function') await r.body.cancel(); } catch (e) { /* ignore */ }
        continue;
      }
      res = r;
      break;
    }

    if (!res.ok || !res.body) {
      const raw = await res.text().catch(() => '');
      return { ok: false, status: res.status, error: friendlyHttp(res.status, res.statusText, raw), raw };
    }

    // 服务商忽略了 stream、直接给整包 JSON —— 兼容一下
    // （有些 fetch 实现/测试桩没有 headers 或 body，这里也一并兜住）
    const ctype = (res.headers && typeof res.headers.get === 'function')
      ? String(res.headers.get('content-type') || '')
      : '';
    if (ctype.includes('application/json') || !res.body) {
      const raw = await res.text().catch(() => '');
      touch();
      let text = '';
      try {
        const j = JSON.parse(raw);
        text = j?.choices?.[0]?.message?.content || j?.choices?.[0]?.delta?.content || '';
      } catch (e) { /* ignore */ }
      if (onDelta && text) { try { onDelta(text); } catch (e) { /* ignore */ } }
      return { ok: true, text: String(text || ''), raw };
    }

    // 正常 SSE：逐行解析，把 delta 拼起来
    const reader = res.body.getReader();
    const decoder = new TextDecoder('utf-8');
    let buffer = '';
    let full = '';

    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      // ★ 收到任意分片（含思维链、心跳、注释）就续命，而不是按总时长掐断
      touch();
      buffer += decoder.decode(value, { stream: true });
      const lines = buffer.split('\n');
      buffer = lines.pop() || '';

      for (const rawLine of lines) {
        const line = rawLine.trim();
        if (!line || line.startsWith(':')) continue;
        // 允许 "data:" 与 "data: " 两种写法
        let payload = '';
        if (line.startsWith('data:')) payload = line.slice(5).trim();
        else if (line.startsWith('{')) payload = line;   // 有些网关不写 data: 前缀
        else continue;
        if (!payload || payload === '[DONE]') continue;
        try {
          const j = JSON.parse(payload);
          const d = j?.choices?.[0]?.delta || {};
          // 推理模型（hy4 等）先吐一大段 reasoning_content 再吐正文。
          // 思维链不进正文，但要让调用方知道「还在动」。
          const reasoning = d.reasoning_content ?? d.reasoning ?? '';
          if (reasoning && onReasoning) {
            try { onReasoning(String(reasoning)); } catch (e) { /* ignore */ }
          }
          const delta = d.content ?? j?.choices?.[0]?.message?.content ?? '';
          if (delta) {
            full += delta;
            if (onDelta) { try { onDelta(delta); } catch (e) { /* ignore */ } }
          }
        } catch (e) {
          // 分片不完整就忽略，下一轮会补
        }
      }
    }

    return { ok: true, text: full };
  } catch (e) {
    const m = String((e && e.message) || e);
    if (e && (e.name === 'AbortError' || /aborted/i.test(m))) return abortResult();
    return { ok: false, error: m + netHint(m) };
  } finally {
    stopTimers();
  }
}

function netHint(m) {
  if (/ENOTFOUND|EAI_AGAIN|getaddrinfo/i.test(m)) return '（域名解析失败，检查接口地址是否写错、或网络/DNS 是否正常）';
  if (/ECONNREFUSED|ETIMEDOUT|ECONNRESET|socket hang up/i.test(m)) return '（连接不上服务器，检查网络、代理，或该地址是否需要代理才能访问）';
  if (/certificate|SSL|TLS/i.test(m)) return '（证书校验失败，可能是代理软件拦截了 HTTPS）';
  return '';
}

/** 把服务端返回的错误整理成人能看懂的一句话 */
function friendlyHttp(status, statusText, raw) {
  let msg = '';
  try {
    const j = JSON.parse(raw);
    msg = j?.error?.message || j?.msg || j?.message || '';
  } catch (e) { /* ignore */ }
  const head = `HTTP ${status} ${statusText || ''}`.trim();
  const tail = msg ? ` · ${msg}` : (raw ? ` · ${String(raw).slice(0, 200)}` : '');
  const hint = /non-stream|stream/i.test(raw)
    ? '（该接口要求流式请求，程序已默认流式；若仍报错请检查接口地址）'
    : '';
  return head + tail + hint;
}

/**
 * 思维链进度：推理模型在吐正文前会先吐几十秒 reasoning_content，
 * 界面一个字不出就会被当成「卡死/自己中断」。每累计 STEP 字推一次进度，
 * 既不刷 IPC 洪水，也让主人看得见「它还在动」。
 *
 * 纯函数：state 由调用方持有 {chars, sent}，sender 注入（可传 null 做单测）。
 * @returns 同一份 state（原地更新）
 */
function noteThinking(state, delta, sender, channel = 'chat:thinking') {
  const STEP = 200;
  state.chars += String(delta || '').length;
  if (state.chars - state.sent < STEP) return state;
  state.sent = state.chars;
  try {
    if (sender && !(typeof sender.isDestroyed === 'function' && sender.isDestroyed())) {
      sender.send(channel, { chars: state.chars });
    }
  } catch (e) { /* ignore */ }
  return state;
}

module.exports = { collectChat, normalizeBaseUrl, chatUrls, friendlyHttp, noteThinking };
