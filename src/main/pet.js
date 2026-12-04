'use strict';
/**
 * 桌面宠物（QQ 企鹅式）
 *
 * 窗口要点：
 *  - frame:false / transparent / skipTaskbar / focusable:false —— 不抢焦点、不进任务栏
 *  - 默认 setIgnoreMouseEvents(true, { forward: true })：整窗鼠标穿透，
 *    但鼠标移动事件仍会转发给渲染进程，渲染层据此在「鼠标进入宠物身体」时
 *    切回 setIgnoreMouseEvents(false) 接管点击/拖拽，离开后再穿透。
 *  - 宠物状态存 userData/jarvis/pet.json（心情 / 饱食 / 等级 / 当前动物 ...）
 */
const { app, BrowserWindow, ipcMain, screen } = require('electron');
const path = require('path');
const fs = require('fs');
const screenProbe = require('./screen-probe');

const PET_W = 240;
const PET_H_MIN = 80;
const PET_H_MAX = 400;

// 运行期自检参数
const DRIFT_TOLERANCE = 24;   // 宽/高偏离超过这么多像素才算「跑偏」
const FIX_COOLDOWN = 30000;   // 两次纠正之间的最小间隔，别和系统抢
const TRIM_COOLDOWN = 8000;   // 热路径纠偏的最小间隔
const TRIM_LOG_LIMIT = 8;     // 热路径日志最多记这么多条，避免刷屏
const TOP_RESYNC_MS = 30000;  // 重夺「最上层」的间隔（见 resyncTop 注释）

/**
 * 改窗口尺寸。
 *
 * 关键坑：`resizable: false` 的窗口，Electron 会把 min/max 尺寸钉死成「当前尺寸」。
 * 于是 setSize 只能变大、不能变小 —— 窗口一旦被撑大（历史版本里真的出现过
 * 高度变成 1500+ 的情况），就再也缩不回来，宠物被顶到屏幕外，看起来就是
 * 「宠物没显示」。所以改尺寸前先把约束清掉。
 */
function applySize(h) {
  if (!petWin || petWin.isDestroyed()) return false;
  try {
    petWin.setMinimumSize(0, 0);
    petWin.setMaximumSize(0, 0);
    petWin.setSize(PET_W, Math.round(h));
    return true;
  } catch (e) {
    log('调整宠物体型失败: ' + ((e && e.message) || e));
    return false;
  }
}

let petWin = null;
let api = null; // { loadRenderer, getConfig, log }

/**
 * 移动宠物窗口。
 *
 * 大坑：在这台机器（Windows + transparent + 软件渲染）上，对宠物窗口调
 * `setPosition()`，每调一次窗口高度就 +1px。散步时渲染层每秒调十几次，
 * 一分钟就能把窗口「长」到六七百像素高，宠物被挤到屏幕上方 ——
 * 用户看到的现象就是「桌面宠物没显示」。
 *
 * 所以位置一律走 `setBounds` 并**显式带上宽高**：尺寸是被绝对指定的，
 * 不会像 setPosition 那样在「当前尺寸」上累加。宽高固定传期望值，
 * 千万别把 `getSize()` 量到的值喂回去 —— 那同样会一次 +1px 地累加。
 */
function moveWindow(x, y) {
  if (!petWin || petWin.isDestroyed()) return false;
  const nx = Math.round(Number(x) || 0);
  const ny = Math.round(Number(y) || 0);
  try {
    const want = petHeight();
    const [cx, cy] = petWin.getPosition();
    const [cw, ch] = petWin.getSize();

    // 位置没动、尺寸也在容差内 → 什么都不用做。
    // 散步时这里每秒会被调十几次，省掉无谓的窗口操作。
    if (cx === nx && cy === ny && Math.abs(ch - want) <= 1 && Math.abs(cw - PET_W) <= 1) return true;

    // 注意：height 必须传「绝对期望值」，不能传当前尺寸。
    // 透明窗口在 Windows 上会有 1px 取整，把量到的尺寸再喂回去会逐次累加
    // （254 → 255 → 256 …），传常量则只在期望值附近 ±1 抖动，不会跑飞。
    petWin.setBounds({ x: nx, y: ny, width: PET_W, height: want });
    return true;
  } catch (e) {
    log('移动宠物失败: ' + ((e && e.message) || e));
    return false;
  }
}

// ---------- 最上层（z 序）维护 ----------
/**
 * 把宠物窗口重新顶到「置顶窗口组」的最上面。
 *
 * 为什么需要它：`alwaysOnTop: true` 只保证窗口属于**置顶组**，不保证组内次序。
 * Windows 上同组窗口按「谁最后被激活/创建」排前后 —— 于是任何后出现的置顶窗口
 * （会议共享视图、全屏播放器、悬浮歌词、下载悬浮窗…）都会把宠物压在下面，
 * 而且它自己不会回来。实测：宠物窗口 WS_EX_TOPMOST / WS_VISIBLE 全都正常、
 * getSize/getPosition 也对，用 desktopCapturer 抓屏却完全看不到它 ——
 * 用户看到的现象就是「桌面宠物没显示」，并且怎么重启都没用（只要那个窗口还在）。
 *
 * `moveTop()` 对应 SetWindowPos(HWND_TOP)，能把窗口移到置顶组最前。
 */
function resyncTop(reason = '') {
  if (!petWin || petWin.isDestroyed()) return false;
  const c = cfg();
  if (c.petTop === false) return false;       // 主人自己关了置顶，就别抢
  if (c.petKeepTop === false && reason === 'timer') return false; // 只关了周期重夺
  try {
    // 'screen-saver' 是 macOS 上的级别；Windows 忽略该参数但会置 HWND_TOPMOST
    petWin.setAlwaysOnTop(true, 'screen-saver');
    petWin.moveTop();
    return true;
  } catch (e) {
    log('重夺最上层失败: ' + ((e && e.message) || e));
    return false;
  }
}

let lastResyncAt = 0;
/** 周期重夺最上层（有冷却，避免短时间内反复调用） */
function tickTop() {
  if (!petWin || petWin.isDestroyed()) return false;
  if (Date.now() - lastResyncAt < TOP_RESYNC_MS - 500) return false;
  lastResyncAt = Date.now();
  return resyncTop('timer');
}

/**
 * 硬恢复：销毁窗口重建。
 *
 * `show()` 只能让「窗口还在、只是被藏起来」的情况恢复；如果窗口表面本身坏了
 * （透明 + 软件渲染的窗口在休眠唤醒 / 切换显示器 / 会话解锁后，偶发出现
 * 「API 说可见、屏幕上却没有」的坏表面），只有重建才治得好。
 */
function hardRecover(reason = '') {
  log(`宠物硬恢复（${reason || '未知'}）`);
  closePetWindow();
  createPetWindow();
  return true;
}

// ---------- 状态文件 ----------
function petStateFile() {
  const dir = path.join(app.getPath('userData'), 'jarvis');
  try {
    if (!fs.existsSync(dir)) fs.mkdirSync(dir, { recursive: true });
  } catch (e) { /* ignore */ }
  return path.join(dir, 'pet.json');
}

const DEFAULT_PET_STATE = {
  animal: 'penguin',
  mood: 80,
  hunger: 70,
  level: 1,
  exp: 0,
  lastSeen: 0,
  autoWalk: false,
  sleeping: false
};

function readState() {
  try {
    const p = petStateFile();
    if (fs.existsSync(p)) {
      const raw = JSON.parse(fs.readFileSync(p, 'utf-8'));
      return { ...DEFAULT_PET_STATE, ...(raw || {}) };
    }
  } catch (e) { /* ignore */ }
  return { ...DEFAULT_PET_STATE, lastSeen: Date.now() };
}

function writeState(s) {
  try {
    fs.writeFileSync(petStateFile(), JSON.stringify(s || {}, null, 2), 'utf-8');
    return true;
  } catch (e) {
    return false;
  }
}

function cfg() {
  return (api && api.getConfig) ? (api.getConfig() || {}) : {};
}

function log(msg) {
  if (api && api.log) api.log(msg);
}

function petHeight() {
  const size = Number(cfg().petSize) || 120;
  const s = Math.min(Math.max(size, 80), 240);
  return Math.round(s + 130);
}

// ---------- 窗口 ----------
function createPetWindow() {
  if (petWin && !petWin.isDestroyed()) {
    revealPet('already-exists');
    return petWin;
  }

  const { workArea } = screen.getPrimaryDisplay();
  const h = petHeight();

  petWin = new BrowserWindow({
    width: PET_W,
    height: h,
    x: workArea.x + 80,
    y: workArea.y + workArea.height - h - 6,
    frame: false,
    transparent: true,
    resizable: false,
    movable: false,
    minimizable: false,
    maximizable: false,
    skipTaskbar: true,
    alwaysOnTop: true,
    hasShadow: false,
    focusable: false,
    show: false,
    fullscreenable: false,
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
      backgroundThrottling: false
    }
  });

  petWin.setAlwaysOnTop(cfg().petTop !== false, 'screen-saver');
  try {
    petWin.setVisibleOnAllWorkspaces(true, { visibleOnFullScreen: true });
  } catch (e) { /* ignore */ }

  // 关键：默认穿透，但转发鼠标移动给页面，让页面决定何时接管
  petWin.setIgnoreMouseEvents(true, { forward: true });

  api.loadRenderer(petWin, 'pet.html');

  // 三条路各自尝试把窗口显示出来。
  // 只挂 ready-to-show 是不够的：透明 + 软件渲染（本应用在 Windows 上默认走
  // 软件渲染）时，这个事件有概率不触发，结果是「窗口建出来了、渲染层也活着，
  // 但 WS_VISIBLE 一直没置上」——用户看到的就是「宠物没显示」。
  petWin.once('ready-to-show', () => revealPet('ready-to-show'));
  petWin.webContents.once('did-finish-load', () => revealPet('did-finish-load'));
  setTimeout(() => revealPet('fallback-timer'), 1500);

  petWin.on('closed', () => { petWin = null; });

  log('宠物窗口已创建');
  return petWin;
}

/**
 * 确保宠物窗口真的「可见」。
 *
 * 幂等，可重复调用；顺便把被改坏的窗口高度纠正回来
 * （历史上有过窗口尺寸跑偏到几千像素、导致宠物被顶到屏幕外的情况）。
 */
function revealPet(reason = '') {
  if (!petWin || petWin.isDestroyed()) return false;
  try {
    const want = petHeight();
    const [w, h] = petWin.getSize();
    // 只在「明显跑偏」时才纠正：Windows 下 getSize() 会比请求值多几个像素，
    // 卡死相等会变成每次显示都白调一次 setSize。
    if (Math.abs(h - want) > 8 || Math.abs(w - PET_W) > 8) {
      log(`宠物体型修正 ${w}x${h} → ${PET_W}x${want}（${reason}）`);
      applySize(want);
    }
    petWin.setAlwaysOnTop(cfg().petTop !== false, 'screen-saver');
  } catch (e) { /* ignore */ }

  try {
    if (!petWin.isVisible()) petWin.show();
  } catch (e) {
    log('宠物显示失败: ' + ((e && e.message) || e));
    return false;
  }

  // 刚显示出来的窗口会被排到置顶组末尾 —— 顺手顶到最前面，
  // 否则上面只要压着一个会议/播放器窗口，宠物就白显示了。
  resyncTop(reason || 'reveal');

  // 万一原点跑到屏幕外（多屏切换 / 分辨率变化），拉回来
  try {
    const { workArea } = screen.getPrimaryDisplay();
    const [x, y] = petWin.getPosition();
    const [w, h] = petWin.getSize();
    const inside = x + w > workArea.x && x < workArea.x + workArea.width
      && y + h > workArea.y && y < workArea.y + workArea.height;
    if (!inside) {
      log(`宠物在屏幕外 (${x},${y})，拉回主屏（${reason}）`);
      rescue();
    }
  } catch (e) { /* ignore */ }

  try {
    petWin.webContents.send('config:update', (api.getSanitizedConfig || api.getConfig)());
  } catch (e) { /* ignore */ }

  // 顺手告诉渲染层「现在谁是桌面入口 / 谁来托管唤醒监听」。
  // 窗口可能是刚重建的，它得知道自己要不要把语音唤醒接过来。
  try {
    if (api.entryStatus) petWin.webContents.send('entry:host', api.entryStatus());
  } catch (e) { /* ignore */ }

  if (reason) log(`宠物已显示（${reason}）`);
  return true;
}

/** 把宠物叫回主屏右下角并显示 —— 「找不到宠物」时的一键救援 */
function rescue() {
  fixIneffective = false;
  lastFixAt = 0;
  lastTrimAt = 0;
  if (!petWin || petWin.isDestroyed()) {
    createPetWindow();
    return true;
  }
  try {
    const { workArea } = screen.getPrimaryDisplay();
    const h = petHeight();
    applySize(h);
    moveWindow(
      Math.round(workArea.x + workArea.width - PET_W - 60),
      Math.round(workArea.y + workArea.height - h - 6)
    );
  } catch (e) { /* ignore */ }
  return revealPet('rescue');
}

/** 重新载入宠物页面（改过主题 / 界面白屏时用） */
function reloadPet() {
  if (!petWin || petWin.isDestroyed()) return createPetWindow();
  try { petWin.webContents.reload(); } catch (e) { /* ignore */ }
  setTimeout(() => revealPet('reload'), 900);
  return true;
}

/** 诊断快照：排查「宠物没显示」时用 */
function diag() {
  const c = cfg();
  if (!petWin || petWin.isDestroyed()) {
    return { exists: false, enabled: c.petEnabled !== false, expectedHeight: petHeight() };
  }
  const [w, h] = petWin.getSize();
  const [x, y] = petWin.getPosition();
  let onScreen = false;
  try {
    // 只要和**任意**一块屏幕的可见区域有交集就算在屏幕上（多屏时主屏判断会误报）
    onScreen = screen.getAllDisplays().some((d) => {
      const a = d.workArea;
      return x + w > a.x && x < a.x + a.width && y + h > a.y && y < a.y + a.height;
    });
  } catch (e) { /* ignore */ }
  let top = null;
  try { top = petWin.isAlwaysOnTop(); } catch (e) { /* ignore */ }
  return {
    exists: true,
    enabled: c.petEnabled !== false,
    visible: petWin.isVisible(),
    size: [w, h],
    pos: [x, y],
    expectedHeight: petHeight(),
    opacity: petWin.getOpacity(),
    alwaysOnTop: top,
    onScreen,
    pixel: lastPixelProbe
  };
}

/**
 * 召唤：把宠物挪到鼠标所在的屏幕上并顶到最前。
 * 主人找不到宠物时（托盘菜单 / 快捷键 / 设置页）都走这里。
 */
function summon() {
  let target = null;
  try {
    const d = screen.getDisplayNearestPoint(screen.getCursorScreenPoint());
    target = d && d.workArea ? d.workArea : null;
  } catch (e) { /* ignore */ }
  if (!target) return rescue();

  if (!petWin || petWin.isDestroyed()) {
    createPetWindow();
    return true;
  }
  try {
    const h = petHeight();
    applySize(h);
    moveWindow(
      Math.round(target.x + target.width - PET_W - 60),
      Math.round(target.y + target.height - h - 6)
    );
  } catch (e) { /* ignore */ }
  lastResyncAt = 0;
  const ok = revealPet('summon');
  resyncTop('summon');
  try { petSay('我在这儿～'); } catch (e) { /* ignore */ }
  return ok;
}

let lastFixAt = 0;
let fixIneffective = false;   // 纠正过但 setSize 被系统忽略 —— 记一次就够，别死循环

/**
 * 运行期自检：宠物窗口是不是还老实待在屏幕上、尺寸还对。
 *
 * 为什么需要它：透明 + 软件渲染的窗口在某些机器上会「自己长高」，
 * 一旦高过屏幕，宠物就被顶到可见区域之外 —— 用户看到的现象就是
 * 「宠物没显示」。启动时查一次不够，得在运行期一直盯着。
 *
 * 只在真的有问题时才动手（默认 60s 一次，偏差 > 24px 且过了冷却），
 * 并且如果一次 setSize 没生效就直接放弃，避免和系统互相刷尺寸。
 */
let invisibleStreak = 0;

// ---------- 像素级自检 ----------
// 上面所有检查都建立在「isVisible() 说真话」的前提上。但透明 + 软件渲染的窗口
// 还有一种坏法：WS_VISIBLE 置着、尺寸位置全对、渲染进程活着，屏幕上却没有它的
// 任何像素（本机 2026-12-04 实测：宠物和悬浮球同时中招，看门狗日志全绿）。
// 这种状态只有抓屏比对才看得出来 —— 交给 screen-probe 的两帧差分。
const PIXEL_CHECK_COOLDOWN = 90 * 1000;  // 像素自检最短间隔（两帧抓屏有点成本，别每分钟都来）
let petWatcher = null;
let lastPixelProbe = null;  // 给 diag() 看的最近一次探测结果

function ensurePetWatcher() {
  if (petWatcher) return petWatcher;
  petWatcher = screenProbe.createWatcher({
    tag: 'pet',
    getWindow: () => petWin,
    probe: screenProbe.windowProbe(() => petWin),
    repairs: [
      // 第 1 刀最轻：藏起来再亮出来，多数「表面僵死」这一下就能救回来
      async () => {
        if (!petWin || petWin.isDestroyed()) return false;
        try { petWin.hide(); } catch (e) { /* ignore */ }
        setTimeout(() => revealPet('像素自检·软恢复'), 250);
        return true;
      },
      // 第 2 刀才动手术：整个重建（表面真坏了只有重建治得好）
      async () => hardRecover('像素自检连续两次屏幕上找不到')
    ],
    cooldownMs: PIXEL_CHECK_COOLDOWN
  });
  return petWatcher;
}

/** 像素自检入口：selfCheck 里基础检查全绿后触发，异步不阻塞看门狗 */
function pixelSelfCheck() {
  // 主人关了宠物就别折腾；窗口还在加载的探测内部会自己跳过
  if (cfg().petEnabled === false) return Promise.resolve({ ran: false, note: 'disabled' });
  return ensurePetWatcher().tick().then((r) => {
    lastPixelProbe = { at: Date.now(), ...r };
    if (r.ran && r.onScreen === false) {
      log(`像素自检：屏幕上找不到宠物（diff=${r.diff}）→ ${r.repair != null ? `执行修复#${r.repair}` : '观察'}`);
    }
    return r;
  }).catch((e) => {
    lastPixelProbe = { at: Date.now(), onScreen: null, note: 'watcher-error' };
    log('像素自检失败: ' + ((e && e.message) || e));
    return { ran: false, note: 'error' };
  });
}


function selfCheck() {
  if (!petWin || petWin.isDestroyed()) {
    // 窗口整个没了（被系统回收 / 渲染进程崩了），直接重建
    invisibleStreak++;
    if (invisibleStreak >= 2 && cfg().petEnabled !== false) {
      invisibleStreak = 0;
      hardRecover('窗口不存在');
      return { ok: true, fixed: '窗口不存在 → 已重建', diag: diag() };
    }
    return { ok: true, fixed: '', exists: false };
  }

  const d = diag();
  if (d.enabled === false) { invisibleStreak = 0; return { ok: true, fixed: '', diag: d }; }

  if (!d.visible) {
    invisibleStreak++;
    // 第一次先温和唤起；连续两次都不可见，说明窗口表面坏了，直接重建
    if (invisibleStreak >= 2) {
      invisibleStreak = 0;
      hardRecover('连续两次不可见');
      return { ok: true, fixed: '连续两次不可见 → 已重建窗口', diag: diag() };
    }
    revealPet('self-check');
    return { ok: true, fixed: '不可见 → 已唤出', diag: diag() };
  }
  invisibleStreak = 0;

  // 在屏幕上但可能被别的置顶窗口压住 —— 无从探测，只能周期性重夺
  tickTop();

  // API 层全绿也不代表真在屏上（透明窗口表面会僵死）—— 像素级复核兜底
  try { pixelSelfCheck(); } catch (e) { /* ignore */ }

  if (fixIneffective) return { ok: true, fixed: '', diag: d };

  const drift = Math.max(Math.abs(d.size[0] - PET_W), Math.abs(d.size[1] - d.expectedHeight));
  if (drift <= DRIFT_TOLERANCE) return { ok: true, fixed: '', diag: d };
  if (Date.now() - lastFixAt < FIX_COOLDOWN) return { ok: true, fixed: '', diag: d };

  lastFixAt = Date.now();
  const before = d.size.join('x');
  applySize(d.expectedHeight);
  let after = before;
  try { after = petWin.getSize().join('x'); } catch (e) { /* ignore */ }

  if (after === before) {
    fixIneffective = true;
    return { ok: false, fixed: `尺寸纠正无效（setSize 被忽略，仍为 ${before}）`, diag: d };
  }
  return { ok: true, fixed: `尺寸纠正 ${before} → ${after}`, diag: diag() };
}

let lastTrimAt = 0;
let trimsLogged = 0;

/**
 * 热路径上的廉价纠偏。
 *
 * 散步时渲染层每秒会调几十次 bounds/move，所以这里只做一次 getSize + 一次比较，
 * 真的跑偏了才动手。透明窗口在部分机器上会持续「自己长大」，60s 一次的看门狗
 * 够保命，但宠物会先飘上去再被拽回来；挂到散步路径上能把偏差压到亚秒级，
 * 宠物看起来才是稳稳站在地上的。
 */
function trimSize(tag) {
  if (!petWin || petWin.isDestroyed() || fixIneffective) return false;
  if (Date.now() - lastTrimAt < TRIM_COOLDOWN) return false;

  let size;
  try { size = petWin.getSize(); } catch (e) { return false; }
  const want = petHeight();
  if (Math.max(Math.abs(size[0] - PET_W), Math.abs(size[1] - want)) <= DRIFT_TOLERANCE) return false;

  lastTrimAt = Date.now();
  const before = size.join('x');
  applySize(want);
  let after = before;
  try { after = petWin.getSize().join('x'); } catch (e) { /* ignore */ }

  if (after === before) {
    fixIneffective = true;
    log(`宠物尺寸纠偏无效（setSize 被忽略，仍为 ${before}）`);
    return false;
  }
  if (trimsLogged < TRIM_LOG_LIMIT) {
    trimsLogged++;
    log(`宠物尺寸纠偏（${tag}）${before} → ${after}`);
  }
  return true;
}

function closePetWindow() {
  if (petWin && !petWin.isDestroyed()) {
    petWin.destroy();
    petWin = null;
  }
}

function showPet() {
  if (petWin && !petWin.isDestroyed()) {
    revealPet('show');
    return true;
  }
  createPetWindow();
  return true;
}

function hidePet() {
  if (petWin && !petWin.isDestroyed()) petWin.hide();
  return true;
}

function togglePet() {
  if (petWin && !petWin.isDestroyed() && petWin.isVisible()) return hidePet();
  return showPet();
}

/**
 * 宠物 × Agent 联动：把小问的工作状态演出来。
 *
 * action 取值：
 *   think  —— 正在思考（模型还没吐字）
 *   work   —— 正在调用工具（opts.tool 可带工具名，宠物气泡会念出来）
 *   done   —— 顺利答完
 *   error  —— 失败 / 报错
 *   listen —— 正在听主人说话（唤醒词命中、录音中）
 *   idle   —— 收工，回到待机
 */
function petAct(action, opts = {}) {
  if (!action) return false;
  if (!petWin || petWin.isDestroyed()) return false;
  // 要说要给主人看的时候，顺手保证它真的在最上层 —— 不然演得再热闹也看不见
  resyncTop('act');
  try {
    petWin.webContents.send('pet:act', {
      action: String(action),
      text: opts.text ? String(opts.text) : '',
      tool: opts.tool ? String(opts.tool) : '',
      ts: Date.now()
    });
    return true;
  } catch (e) {
    return false;
  }
}

/** 让宠物替小问播报一句话（AI 回答结束时调用） */
function petSay(text) {
  if (!text) return;
  if (!petWin || petWin.isDestroyed()) return;
  resyncTop('say');
  try {
    petWin.webContents.send('pet:say', String(text));
  } catch (e) { /* ignore */ }
}

function isVisible() {
  return !!(petWin && !petWin.isDestroyed() && petWin.isVisible());
}

// ---------- IPC ----------
function registerPetIpc() {
  ipcMain.handle('pet:state-get', () => readState());
  ipcMain.handle('pet:state-save', (_e, s) => writeState(s));

  // 渲染层就绪：切到「穿透 + 转发鼠标」
  ipcMain.handle('pet:ready', () => {
    if (petWin && !petWin.isDestroyed()) {
      petWin.setIgnoreMouseEvents(true, { forward: true });
    }
    return true;
  });

  // 渲染层请求接管 / 释放鼠标
  ipcMain.handle('pet:set-mouse', (_e, ignore) => {
    if (!petWin || petWin.isDestroyed()) return false;
    petWin.setIgnoreMouseEvents(!!ignore, { forward: true });
    return true;
  });

  ipcMain.handle('pet:drag-move', (_e, { dx, dy } = {}) => {
    if (!petWin || petWin.isDestroyed()) return false;
    const [x, y] = petWin.getPosition();
    return moveWindow(x + (dx || 0), y + (dy || 0));
  });

  ipcMain.handle('pet:move-to', (_e, x, y) => {
    if (!petWin || petWin.isDestroyed()) return false;
    trimSize('散步');
    return moveWindow(x, y);
  });

  ipcMain.handle('pet:get-bounds', () => {
    if (!petWin || petWin.isDestroyed()) return null;
    trimSize('取边界');
    const [x, y] = petWin.getPosition();
    const [w, h] = petWin.getSize();
    const { workArea } = screen.getDisplayNearestPoint(screen.getCursorScreenPoint());
    return {
      x, y, w, h,
      workArea: { x: workArea.x, y: workArea.y, width: workArea.width, height: workArea.height }
    };
  });

  // 松手贴底 + 边界限制（宠物永远站在「地面」上）
  ipcMain.handle('pet:snap', () => {
    if (!petWin || petWin.isDestroyed()) return false;
    const { workArea } = screen.getDisplayNearestPoint(screen.getCursorScreenPoint());
    const [x, y] = petWin.getPosition();
    const [w, h] = petWin.getSize();
    const EDGE = 6;
    const SNAP = 80;

    let nx = x;
    let ny = y;

    // 靠近底部 80px 内 → 贴地（这样宠物始终站在任务栏上方）
    if (Math.abs(y + h - (workArea.y + workArea.height)) < SNAP) {
      ny = workArea.y + workArea.height - h - EDGE;
    }
    if (Math.abs(x - workArea.x) < SNAP) nx = workArea.x + EDGE;
    else if (Math.abs(x + w - (workArea.x + workArea.width)) < SNAP) {
      nx = workArea.x + workArea.width - w - EDGE;
    }

    nx = Math.min(Math.max(nx, workArea.x), workArea.x + workArea.width - w);
    ny = Math.min(Math.max(ny, workArea.y), workArea.y + workArea.height - h);

    moveWindow(nx, ny);
    return true;
  });

  // 任意窗口（对话面板）请求宠物播报
  ipcMain.handle('pet:say-out', (_e, text) => {
    petSay(text);
    return true;
  });

  // 任意窗口请求宠物演出 Agent 状态
  ipcMain.handle('pet:act-out', (_e, p) => petAct(p && p.action, p || {}));

  ipcMain.handle('pet:hide', () => {
    // 隐藏宠物和「关掉宠物」是同一件事：桌面上不能两个入口都没有。
    // 走统一开关 → 配置落盘 + 悬浮球自动回来接班。
    if (api && api.setEnabled) {
      api.setEnabled(false);
      return true;
    }
    return hidePet();
  });
  ipcMain.handle('pet:show', () => {
    if (api && api.setEnabled) {
      api.setEnabled(true);
      return true;
    }
    return showPet();
  });
  ipcMain.handle('pet:toggle', () => {
    if (api && api.setEnabled && api.getConfig) {
      const on = api.getConfig().petEnabled !== false;
      api.setEnabled(!on);
      return !on;
    }
    return togglePet();
  });
  ipcMain.handle('pet:visible', () => isVisible());
  ipcMain.handle('pet:rescue', () => rescue());
  ipcMain.handle('pet:reload', () => reloadPet());
  ipcMain.handle('pet:diag', () => diag());
  ipcMain.handle('pet:summon', () => summon());
  ipcMain.handle('pet:hard-recover', () => hardRecover('手动'));
  ipcMain.handle('pet:top', () => resyncTop('手动'));

  ipcMain.handle('pet:set-opacity', (_e, val) => {
    if (!petWin || petWin.isDestroyed()) return false;
    const v = Number(val);
    petWin.setOpacity(isNaN(v) ? 1 : Math.min(Math.max(v, 0.25), 1));
    return true;
  });

  ipcMain.handle('pet:set-top', (_e, on) => {
    if (!petWin || petWin.isDestroyed()) return false;
    petWin.setAlwaysOnTop(!!on, 'screen-saver');
    if (on) resyncTop('手动置顶');
    return true;
  });

  ipcMain.handle('pet:resize', () => resize());
}

/** 按新的 petSize 重算窗口高度（底部对齐） */
function resize() {
  if (!petWin || petWin.isDestroyed()) return false;
  const h = petHeight();
  const [, oldH] = petWin.getSize();
  if (h === oldH) return true;
  if (!applySize(h)) return false;
  const [x, y] = petWin.getPosition();
  moveWindow(x, Math.round(y - (h - oldH)));
  return true;
}

/** 分辨率变化后把宠物拉回可见区域并贴底 */
function reposition() {
  if (!petWin || petWin.isDestroyed()) return false;
  const { workArea } = screen.getPrimaryDisplay();
  const [x, y] = petWin.getPosition();
  const [w, h] = petWin.getSize();
  const nx = Math.min(Math.max(x, workArea.x), workArea.x + workArea.width - w);
  const ny = Math.min(Math.max(y, workArea.y), workArea.y + workArea.height - h);
  moveWindow(nx, ny);
  return true;
}

// ---------- 配置联动 ----------
function applyConfig(c) {
  // 配置变了就重新给一次机会：上次纠正失败可能只是时序问题
  fixIneffective = false;
  lastFixAt = 0;
  lastTrimAt = 0;
  const enabled = c.petEnabled !== false;
  if (enabled) {
    if (!petWin || petWin.isDestroyed()) {
      createPetWindow();
    } else {
      revealPet('config');
    }
  } else if (petWin && !petWin.isDestroyed()) {
    petWin.hide();
  }
}

let topTimer = null;

function init(opts = {}) {
  api = {
    loadRenderer: opts.loadRenderer,
    getConfig: opts.getConfig,
    getSanitizedConfig: opts.getSanitizedConfig,
    log: opts.log || (() => {}),
    // 桌面上「宠物 ⇄ 悬浮球」的开关由主进程统一管，这里只留个入口给 IPC 用
    setEnabled: opts.setEnabled || null,
    entryStatus: opts.entryStatus || null
  };
  registerPetIpc();

  // 启动时按配置决定是否出现
  const c = cfg();
  if (c.petEnabled !== false) createPetWindow();

  // 周期性重夺最上层：任何后出现的置顶窗口都会把宠物压到下面，自己不回来
  if (!topTimer) {
    topTimer = setInterval(() => { try { tickTop(); } catch (e) { /* ignore */ } }, TOP_RESYNC_MS);
    if (topTimer.unref) topTimer.unref();
  }
  return { createPetWindow };
}

module.exports = {
  init,
  applyConfig,
  createPetWindow,
  closePetWindow,
  showPet,
  hidePet,
  togglePet,
  revealPet,
  rescue,
  summon,
  reloadPet,
  hardRecover,
  resyncTop,
  diag,
  selfCheck,
  moveWindow,
  trimSize,
  resize,
  reposition,
  pixelSelfCheck,
  petSay,
  petAct,
  isVisible,
  get window() { return petWin; }
};
