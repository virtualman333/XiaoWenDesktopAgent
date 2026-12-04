'use strict';
/**
 * 像素级「在不在屏上」自检
 *
 * 为什么需要它：透明窗口（宠物 / 悬浮球）在 Windows + 软件渲染下会偶发
 * 「窗口表面坏掉」—— WS_VISIBLE 置着、getSize/getPosition/isVisible 全都正常、
 * 渲染进程也活着，但屏幕上就是没有它的任何像素（休眠唤醒 / 切换显示器 /
 * 显示器断电重连后都触发过，也有一头雾水凭空发生的）。现有的看门狗只信
 * `isVisible()`，对这种状态完全失明：自检永远全绿，宠物永远不回来。
 *
 * 怎么探：desktopCapturer 抓宠物所在那块屏，裁出窗口矩形，隔几百毫秒抓两帧
 * 比差异。宠物和悬浮球都有常驻动画（呼吸 / 走路 / 光环旋转），真在屏上
 * 两帧必然有像素差；表面坏掉则这两帧一模一样（背后的桌面是静止的）。
 *
 * 误报边界（宁可漏修、不可误杀）：
 *  - 背后是视频 / 动态壁纸 → 两帧有差 → 判「在屏上」→ 漏修，无害；
 *  - 页面还在加载 / 加载失败 → 探测不了（返回 null），交给已有的生命周期兜底；
 *  - 抓屏失败（权限 / 无会话）→ 同样返回 null，不猜。
 *
 * 纯逻辑（坐标换算 / 帧差分 / 修复升级）全部拆成不碰 Electron 的函数，
 * 配合依赖注入可以在纯 Node 单测里跑（CI 没有图形会话，见 _screen_probe_test.mjs）。
 */
// ---------- 纯逻辑：坐标换算 ----------
/**
 * 把窗口矩形（DIP，虚屏坐标）换算成缩略图上的裁剪区。
 * rect / displayBounds 是 DIP，thumbSize 是真实像素 —— 缩放比从两者之比来，
 * 不信 scaleFactor（个别机器上报的值和缩略图实际尺寸对不上）。
 * 结果四边各外扩 pad 像素，并把裁剪区夹紧在缩略图内。
 */
function computeCrop(rect, displayBounds, thumbSize, pad = 8) {
  const tw = thumbSize.width;
  const th = thumbSize.height;
  if (!tw || !th || !displayBounds.width || !displayBounds.height) return null;
  const scale = tw / displayBounds.width;
  const x = Math.round((rect.x - displayBounds.x) * scale) - pad;
  const y = Math.round((rect.y - displayBounds.y) * scale) - pad;
  const width = Math.round(rect.width * scale) + pad * 2;
  const height = Math.round(rect.height * scale) + pad * 2;
  // 夹紧：至少留 1px，且不越过缩略图边界
  const cx = Math.min(Math.max(0, x), tw - 1);
  const cy = Math.min(Math.max(0, y), th - 1);
  const cw = Math.min(Math.max(1, width), tw - cx);
  const ch = Math.min(Math.max(1, height), th - cy);
  return { x: cx, y: cy, width: cw, height: ch };
}

// ---------- 纯逻辑：帧差分 ----------
/**
 * 两帧（BGRA 位图）抽样比差。返回全帧最大的单通道绝对差；
 * 尺寸对不上 / 空帧返回 -1（探测失败，不是「没变化」）。
 * BGRA 还是 RGBA 不影响结果 —— 比的是逐通道差。
 */
function framesDiff(a, b) {
  if (!a || !b || !a.data || !b.data) return -1;
  if (a.width !== b.width || a.height !== b.height) return -1;
  if (a.width <= 0 || a.height <= 0) return -1;
  const da = a.data;
  const db = b.data;
  const len = Math.min(da.length, db.length);
  if (!len) return -1;
  // 逐像素比（stride=4 字节）：窗口区域裁出来也就几百 KB，全量比不贵；
  // 单个像素变色（眨眼那一下）也逃不掉。
  let max = 0;
  for (let i = 0; i + 3 < len; i += 4) {
    const d0 = da[i] > db[i] ? da[i] - db[i] : db[i] - da[i];
    if (d0 > max) max = d0;
    if (max >= 255) break;
    const d1 = da[i + 1] > db[i + 1] ? da[i + 1] - db[i + 1] : db[i + 1] - da[i + 1];
    if (d1 > max) max = d1;
    const d2 = da[i + 2] > db[i + 2] ? da[i + 2] - db[i + 2] : db[i + 2] - da[i + 2];
    if (d2 > max) max = d2;
  }
  return max;
}

// ---------- 纯逻辑：修复升级 ----------
/**
 * 第 N 次连续探测不到 → 该执行哪个修复。
 * 修复清单按从轻到重排：前几次各用各的，用完之后停在最后一档（最重）
 * 反复用，靠外层的冷却递增避免死循环重建。
 * 返回索引；清单为空返回 -1。
 */
function pickRepair(streak, repairCount) {
  if (streak <= 0 || repairCount <= 0) return -1;
  return Math.min(streak - 1, repairCount - 1);
}

/** 修复一直无效时的退避：冷却 × 3^失败次数，封顶 maxBackoffMs */
function nextBackoff(cooldownMs, repairFails, maxBackoffMs) {
  const b = cooldownMs * Math.pow(3, Math.max(0, repairFails));
  return Math.min(Math.round(b), maxBackoffMs || Infinity);
}

// ---------- Electron 侧：真实抓屏 ----------
let electron = null;
function electronApi() {
  if (electron) return electron;
  electron = require('electron');
  return electron;
}

const GAP_MS = 800;         // 两帧间隔：宠物呼吸 / 悬浮球光环在半秒内必有可见变化
const DIFF_THRESHOLD = 6;   // 任一抽样通道差超过它 = 「有东西在动」
const CAPTURE_DOWNSCALE = 2; // 抓屏按显示器像素的一半要缩略图，省一半内存与比对量

/** 抓 rect 所在显示器，裁出窗口区域，返回 { width, height, data } */
async function grabCrop(rect, deps) {
  const { screen, desktopCapturer } = deps.electron;
  const display = screen.getDisplayMatching(rect);
  const db = display.bounds;
  const sources = await desktopCapturer.getSources({
    types: ['screen'],
    // 显示器物理像素的一半：足够看清 1-2px 的动画边缘位移，内存减半
    thumbnailSize: {
      width: Math.max(1, Math.round(db.width * (display.scaleFactor || 1) / CAPTURE_DOWNSCALE)),
      height: Math.max(1, Math.round(db.height * (display.scaleFactor || 1) / CAPTURE_DOWNSCALE))
    }
  });
  if (!sources || !sources.length) return null;
  // display_id 一般是字符串数字；匹配不上就退回第一块
  let src = sources.find((s) => String(s.display_id) === String(display.id));
  if (!src) src = sources[0];
  const thumb = src.thumbnail;
  if (!thumb || thumb.isEmpty()) return null;
  const size = thumb.getSize();
  const crop = computeCrop(rect, db, size, 8);
  if (!crop) return null;
  const img = thumb.crop(crop);
  const cs = img.getSize();
  if (!cs.width || !cs.height) return null;
  return { width: cs.width, height: cs.height, data: img.toBitmap() };
}

/**
 * 探测一个窗口矩形是不是真的出现在屏幕上。
 * deps.electron 可注入（纯 Node 测试用）；生产走 require('electron')。
 * 返回：
 *   { onScreen: true|false, diff, gapMs } —— 拿到了两帧，结论可信
 *   { onScreen: null, note }              —— 探测不了，不猜
 */
async function probeRegion(rect, opts = {}) {
  const deps = opts.deps || { electron: electronApi() };
  const gap = opts.gapMs != null ? opts.gapMs : GAP_MS;
  const threshold = opts.threshold != null ? opts.threshold : DIFF_THRESHOLD;
  let c1 = null;
  let c2 = null;
  try {
    c1 = await grabCrop(rect, deps);
    if (!c1) return { onScreen: null, note: 'capture-unavailable' };
    await new Promise((r) => setTimeout(r, gap));
    c2 = await grabCrop(rect, deps);
  } catch (e) {
    return { onScreen: null, note: 'capture-error:' + ((e && e.message) || e) };
  }
  if (!c2) return { onScreen: null, note: 'capture-unavailable' };
  const diff = framesDiff(c1, c2);
  if (diff < 0) return { onScreen: null, note: 'frame-mismatch' };
  return { onScreen: diff > threshold, diff, gapMs: gap };
}

/**
 * 「窗口级」探测器：把一个 BrowserWindow 包装成 probe(win)，
 * 前置条件不满足时一律返回 null（探测不了），绝不猜：
 *   - 窗口没了 / 隐藏了 / 不在屏上 → 交给已有的 API 级自检去修
 *   - 透明度降到 0 以下可见阈值 → 那是主人自己调的，不是表面坏了
 *   - 页面还在加载 → 内容还没画出来，两帧全空是正常的
 */
function windowProbe(win, deps, probeOpts = {}) {
  return async function probe() {
    if (!win || win.isDestroyed()) return { onScreen: null, note: 'no-window' };
    if (!win.isVisible()) return { onScreen: null, note: 'hidden' };
    try {
      if (win.getOpacity() < 0.05) return { onScreen: null, note: 'opacity-0' };
      const wc = win.webContents;
      if (wc && wc.isLoading()) return { onScreen: null, note: 'loading' };
    } catch (e) {
      return { onScreen: null, note: 'api-error' };
    }
    const [x, y] = win.getPosition();
    const [w, h] = win.getSize();
    return probeRegion({ x, y, width: w, height: h }, { deps, ...probeOpts });
  };
}

/**
 * 窗口看门狗：周期探测 + 连续失守逐级修复 + 修复无效指数退避。
 *
 *   createWatcher({
 *     tag: 'pet',
 *     getWindow: () => petWin,
 *     probe: windowProbe(petWin),
 *     repairs: [softRecover, hardRecover],   // 从轻到重
 *     cooldownMs: 90 * 1000,
 *     onEvent: (e) => log(...)               // 可选
 *   })
 *
 * tick() 返回本次探测结果（供调用方记日志）；探测命中时重置 streak 与退避。
 * deps.now 可注入（测试驱动时间）。
 */
function createWatcher(opts) {
  const repairs = opts.repairs || [];
  const cooldownMs = opts.cooldownMs != null ? opts.cooldownMs : 90 * 1000;
  const maxBackoffMs = opts.maxBackoffMs != null ? opts.maxBackoffMs : 30 * 60 * 1000;
  const deps = opts.deps || { now: () => Date.now() };

  let streak = 0;        // 连续「屏上找不到」的次数
  let repairFails = 0;   // 修过之后还是找不到的次数（驱动退避）
  let busy = false;
  let lastAt = 0;
  let backoff = cooldownMs;

  async function tick() {
    if (busy) return { ran: false, note: 'busy' };
    // 窗口没了是已有 API 级自检的辖区（它负责重建），这里直接让路
    const win = opts.getWindow ? opts.getWindow() : null;
    if (!win || (typeof win.isDestroyed === 'function' && win.isDestroyed())) {
      return { ran: false, note: 'no-window' };
    }
    const now = deps.now();
    if (lastAt && now - lastAt < backoff) return { ran: false, note: 'cooldown' };
    busy = true;
    lastAt = now;
    try {
      let r;
      try {
        r = await opts.probe();
      } catch (e) {
        // probe 自己抛的异常按「探测不了」处理：不猜、不动手、不拖垮看门狗
        return { ran: true, onScreen: null, note: 'probe-error' };
      }
      if (r.onScreen === true) {
        streak = 0;
        repairFails = 0;
        backoff = cooldownMs;
        return { ran: true, onScreen: true, diff: r.diff };
      }
      if (r.onScreen === null) {
        // 探测不了 ≠ 找不到：证据不足时不动手，也不累积 streak
        return { ran: true, onScreen: null, note: r.note };
      }
      streak += 1;
      const idx = pickRepair(streak, repairs.length);
      if (idx < 0) return { ran: true, onScreen: false, note: 'no-repair' };
      let repaired = false;
      try {
        repaired = await repairs[idx](r) !== false;
      } catch (e) {
        repaired = false;
      }
      // 走到最后一档修复还不见效 → 拉长冷却，别跟系统死磕
      if (streak >= repairs.length) {
        repairFails += 1;
        backoff = nextBackoff(cooldownMs, repairFails, maxBackoffMs);
      }
      return { ran: true, onScreen: false, diff: r.diff, repair: idx, repaired };
    } finally {
      busy = false;
    }
  }

  return {
    tick,
    get state() { return { streak, repairFails, backoff, busy }; },
    /** 测试 / 运维用：手动清零（比如窗口刚被重建过） */
    reset() { streak = 0; repairFails = 0; backoff = cooldownMs; }
  };
}

module.exports = {
  computeCrop,
  framesDiff,
  pickRepair,
  nextBackoff,
  probeRegion,
  windowProbe,
  createWatcher,
  GAP_MS,
  DIFF_THRESHOLD
};
