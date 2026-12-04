/**
 * 像素级「在不在屏上」自检回归测试 —— node build/_screen_probe_test.mjs
 *
 * 背景（2026-12-04 实测）：宠物和悬浮球同时「表面僵死」—— WS_VISIBLE 置着、
 * getSize/getPosition/isVisible 全部正常、渲染进程活着（还在写 pet.json），
 * 但整屏 7680×2160 上找不到它们的任何像素。看门狗只信 isVisible()，
 * 对这种状态永远不修 —— 用户看到的就是「桌面宠物没显示，重启也没用」。
 *
 * 修法：desktopCapturer 两帧差分 + 连续失守逐级修复。这个测试把能搬进
 * 纯 Node 的逻辑全部搬进来（CI 没有图形会话，抓屏类只能本地跑）：
 *   1) computeCrop   —— DIP → 缩略图像素的换算与夹紧
 *   2) framesDiff    —— 帧差分（一致 = 0 / 有差异 = >0 / 异常 = -1）
 *   3) pickRepair    —— 修复升级：前几档各用一次，之后停在最重一档
 *   4) nextBackoff   —— 修不好就指数退避，别跟系统死磕
 *   5) createWatcher —— 状态机：命中清零、探测不了不猜、冷却挡高频
 *   6) windowProbe   —— 前置条件不满足一律「不猜」（null），绝不误杀
 *   7) 结构锁        —— pet.js / main.js 必须真的把像素自检接进看门狗
 */
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
const require = createRequire(import.meta.url);

const probe = require('../src/main/screen-probe.js');

let pass = 0; const fails = [];
const ok = (cond, name, extra) => { if (cond) pass++; else fails.push(name + (extra ? ` → ${extra}` : '')); };
const eq = (a, b, name) => ok(a === b, name, `期望 ${JSON.stringify(b)}，实际 ${JSON.stringify(a)}`);
const section = (s) => console.log('\n' + s);

// ---------------- 1. computeCrop ----------------
section('1. computeCrop：DIP → 缩略图像素');
{
  // 显示器 2560×1440（DIP），缩略图 1280×720（一半），窗口 rect 在 (100,200) 240×250
  const disp = { x: 0, y: 0, width: 2560, height: 1440 };
  const thumb = { width: 1280, height: 720 };
  const c = probe.computeCrop({ x: 100, y: 200, width: 240, height: 250 }, disp, thumb, 8);
  eq(c.x, Math.round(100 / 2) - 8, 'x 按缩略图比例换算再外扩 pad');
  eq(c.y, Math.round(200 / 2) - 8, 'y 同上');
  eq(c.width, 240 / 2 + 16, '宽 = 窗口宽 × 比例 + 两侧 pad');
  eq(c.height, 250 / 2 + 16, '高同理');
  ok(c.x >= 0 && c.y >= 0, '换算结果不为负');

  // 多屏：显示器原点不在 (0,0)
  const c2 = probe.computeCrop({ x: 3000, y: 200, width: 240, height: 250 }, { x: 2560, y: 0, width: 2560, height: 1440 }, thumb, 8);
  eq(c2.x, Math.round((3000 - 2560) / 2) - 8, '多屏：先减显示器原点再换算');

  // 贴边窗口：裁剪区越出缩略图要被夹紧，绝不能拿到负宽高
  const c3 = probe.computeCrop({ x: 2500, y: 1300, width: 240, height: 250 }, disp, thumb, 8);
  ok(c3.x >= 0 && c3.y >= 0, '夹紧后 x/y 不为负');
  ok(c3.x + c3.width <= thumb.width && c3.y + c3.height <= thumb.height, '夹紧后不越过缩略图边界');
  ok(c3.width >= 1 && c3.height >= 1, '夹紧后至少剩 1px（贴边也能比）');

  // 异常输入
  eq(probe.computeCrop({ x: 0, y: 0, width: 10, height: 10 }, disp, { width: 0, height: 0 }), null, '缩略图尺寸为 0 → null');
}

// ---------------- 2. framesDiff ----------------
section('2. framesDiff：两帧差分');
{
  const mk = (w, h, fn) => {
    const data = Buffer.alloc(w * h * 4);
    for (let p = 0; p < w * h; p++) {
      const [b, g, r] = fn(p);
      data[p * 4] = b; data[p * 4 + 1] = g; data[p * 4 + 2] = r; data[p * 4 + 3] = 255;
    }
    return { width: w, height: h, data };
  };
  const a = mk(4, 4, () => [100, 150, 200]);
  eq(probe.framesDiff(a, mk(4, 4, () => [100, 150, 200])), 0, '完全一致的两帧 → 0（表面僵死的特征）');
  ok(probe.framesDiff(a, mk(4, 4, (p) => (p === 5 ? [100, 150, 220] : [100, 150, 200]))) >= 20, '单个像素变色 → 差 > 0（动画在动的特征）');
  ok(probe.framesDiff(a, mk(4, 4, () => [0, 0, 0])) >= 100, '整帧变色 → 大差');
  eq(probe.framesDiff(a, mk(4, 8, () => [1, 2, 3])), -1, '尺寸不一致 → -1（探测失败，不是「没变化」）');
  eq(probe.framesDiff(null, a), -1, '空帧 → -1');
  eq(probe.framesDiff({ width: 0, height: 0, data: Buffer.alloc(0) }, { width: 0, height: 0, data: Buffer.alloc(0) }), -1, '零尺寸 → -1');
}

// ---------------- 3. pickRepair ----------------
section('3. pickRepair：修复从轻到重逐级升级');
{
  eq(probe.pickRepair(1, 2), 0, '第 1 次失守 → 最轻的修复');
  eq(probe.pickRepair(2, 2), 1, '第 2 次失守 → 重一档');
  eq(probe.pickRepair(3, 2), 1, '第 3 次起停在最后一档（不发明第五档）');
  eq(probe.pickRepair(10, 2), 1, '第 10 次还是最后一档');
  eq(probe.pickRepair(1, 1), 0, '只有一档就一直用这一档');
  eq(probe.pickRepair(1, 0), -1, '没配修复 → -1（只观察不动手）');
  eq(probe.pickRepair(0, 2), -1, 'streak=0（命中/未探测）→ -1');
}

// ---------------- 4. nextBackoff ----------------
section('4. nextBackoff：修不好就退避');
{
  eq(probe.nextBackoff(90_000, 0, Infinity), 90_000, '失败 0 次 = 基础冷却');
  eq(probe.nextBackoff(90_000, 1, Infinity), 270_000, '失败 1 次 ×3');
  eq(probe.nextBackoff(90_000, 2, Infinity), 810_000, '失败 2 次 ×9');
  eq(probe.nextBackoff(90_000, 10, 1_800_000), 1_800_000, '封顶生效（30 分钟）');
  eq(probe.nextBackoff(90_000, -1, Infinity), 90_000, '负数失败次数兜回基础值');
}

// ---------------- 5. createWatcher 状态机 ----------------
section('5. createWatcher：命中清零 / 升级 / 退避 / 冷却');
{
  const calls = [];
  // 假时钟每读一次前进 60s：远大于任何退避档位，冷却永远拦不住下一次 tick，
  // 状态机测试只关心「探测结果 → 动作」的映射，不关心真实节奏
  const mkDeps = (start) => ({ now: (() => { let t = start; return () => (t += 60_000); })() });
  const fakeWin = { isDestroyed: () => false };

  // 5a. 连续失守 → 修复逐级升级，之后停在最后一档且退避递增
  {
    const repairs = [async () => calls.push('soft'), async () => calls.push('hard')];
    let result = { onScreen: false, diff: 0 };
    const w = probe.createWatcher({
      getWindow: () => fakeWin,
      probe: async () => result,
      repairs,
      cooldownMs: 1000,
      maxBackoffMs: 10_000,
      deps: mkDeps(0)
    });
    let r = await w.tick();
    eq(calls[calls.length - 1], 'soft', '第 1 次失守 → 软修复');
    eq(r.repair, 0, '返回里标注修复档位');
    r = await w.tick(); // now 前进了 1000ms = 冷却刚好过
    eq(calls[calls.length - 1], 'hard', '第 2 次失守 → 重建');
    r = await w.tick();
    eq(calls[calls.length - 1], 'hard', '第 3 次还是重建（最后一档反复用）');
    ok(w.state.backoff > 1000, `重建不见效后退避拉长（${w.state.backoff}ms）`);
    ok(w.state.repairFails >= 1, 'repairFails 在累计');

    // 5b. 修好了 → streak 与退避全部清零
    result = { onScreen: true, diff: 42 };
    r = await w.tick();
    eq(r.onScreen, true, '修好后探测命中');
    eq(w.state.streak, 0, '命中 → streak 清零');
    eq(w.state.backoff, 1000, '命中 → 退避回基础冷却');
    eq(w.state.repairFails, 0, '命中 → repairFails 清零');
  }

  // 5c. 探测不了（null）→ 不动手也不累积
  {
    calls.length = 0;
    const w = probe.createWatcher({
      getWindow: () => fakeWin,
      probe: async () => ({ onScreen: null, note: 'loading' }),
      repairs: [async () => calls.push('fix')],
      cooldownMs: 1000,
      deps: mkDeps(0)
    });
    await w.tick(); await w.tick(); await w.tick();
    eq(calls.length, 0, '探测不了绝不误杀（一次修复都不执行）');
    eq(w.state.streak, 0, 'streak 不累积');
  }

  // 5d. 冷却期内不重复探测
  {
    let n = 0;
    const deps = (() => { let t = 0; return { now: () => (t += 100) }; })();
    const w = probe.createWatcher({
      getWindow: () => fakeWin,
      probe: async () => { n++; return { onScreen: true, diff: 1 }; },
      repairs: [],
      cooldownMs: 1000,
      deps
    });
    await w.tick(); await w.tick(); await w.tick();
    eq(n, 1, '冷却期内 tick 直接跳过（90s 一检，不是每分钟都抓屏）');
  }

  // 5e. 窗口没了 → 不探测、不报错
  {
    const w = probe.createWatcher({
      getWindow: () => null,
      probe: async () => { throw new Error('不该被调用'); },
      repairs: [],
      deps: mkDeps(0)
    });
    const r = await w.tick();
    eq(r.ran, false, '窗口不存在时 tick 是无害的');
  }

  // 5f. 探测抛异常 → tick 不把异常捅给看门狗
  {
    const w = probe.createWatcher({
      getWindow: () => fakeWin,
      probe: async () => { throw new Error('boom'); },
      repairs: [async () => {}],
      cooldownMs: 1000,
      deps: mkDeps(0)
    });
    let threw = false;
    try { await w.tick(); } catch (e) { threw = true; }
    ok(!threw, 'probe 抛异常被 tick 消化（看门狗不该被像素自检拖垮）');
  }
}

// ---------------- 6. windowProbe 前置条件 ----------------
section('6. windowProbe：前置条件不满足一律「不猜」');
{
  const disp = { bounds: { x: 0, y: 0, width: 2560, height: 1440 }, id: 1, scaleFactor: 2 };
  // 假抓屏：每次 getSources 算抓一帧，帧颜色由 frameColors[帧号] 决定
  //（两帧颜色不同 = 屏幕上有动画；两帧相同 = 静止 = 表面僵死的特征）
  const fakeElectron = (frameColors) => {
    let frame = 0;
    return {
      screen: { getDisplayMatching: () => disp },
      desktopCapturer: {
        getSources: async () => {
          const color = frameColors[Math.min(frame, frameColors.length - 1)];
          frame++;
          return [{
            display_id: '1',
            thumbnail: {
              isEmpty: () => false,
              getSize: () => ({ width: 1280, height: 720 }),
              crop: (c) => ({
                isEmpty: () => false,
                getSize: () => ({ width: c.width, height: c.height }),
                toBitmap: () => {
                  const buf = Buffer.alloc(c.width * c.height * 4);
                  if (color) buf.fill(color);
                  return buf;
                }
              })
            }
          }];
        }
      }
    };
  };
  const mkWin = (over = {}) => ({
    isDestroyed: () => false,
    isVisible: () => true,
    getOpacity: () => 1,
    webContents: { isLoading: () => false },
    getPosition: () => [100, 200],
    getSize: () => [240, 250],
    ...over
  });

  // 两帧颜色不同的抓屏 = 有动画 = 在屏上
  {
    const el = fakeElectron([10, 200]);
    const p = probe.windowProbe(mkWin(), { electron: el }, { gapMs: 1 });
    const r = await p();
    eq(r.onScreen, true, '两帧有差异 → 判「在屏上」');
    ok(r.diff >= 100, `diff 报出来（${r.diff}）`);
  }
  // 两帧一样 = 静止 = 不在屏上
  {
    const el = fakeElectron([10, 10]);
    const p = probe.windowProbe(mkWin(), { electron: el }, { gapMs: 1 });
    const r = await p();
    eq(r.onScreen, false, '两帧一模一样 → 判「不在屏上」（表面僵死的特征）');
  }
  // 各种前置条件 → null（不猜）
  {
    const el = fakeElectron([10, 200]);
    const cases = [
      [mkWin({ isDestroyed: () => true }), '窗口已销毁'],
      [mkWin({ isVisible: () => false }), '窗口隐藏（API 级自检的事）'],
      [mkWin({ getOpacity: () => 0 }), '透明度 0（主人自己调的）'],
      [mkWin({ webContents: { isLoading: () => true } }), '页面还在加载']
    ];
    for (const [win, name] of cases) {
      const r = await probe.windowProbe(win, { electron: el }, { gapMs: 1 })();
      eq(r.onScreen, null, `${name} → 不猜`);
    }
  }
  // 抓屏失败 → null
  {
    const el = {
      screen: { getDisplayMatching: () => disp },
      desktopCapturer: { getSources: async () => [] }
    };
    const r = await probe.windowProbe(mkWin(), { electron: el }, { gapMs: 1 })();
    eq(r.onScreen, null, '抓不到屏（权限/无会话）→ 不猜');
  }
}

// ---------------- 7. 结构锁 ----------------
section('7. 结构锁：像素自检必须真的接进看门狗');
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
{
  const petSrc = fs.readFileSync(path.join(ROOT, 'src/main/pet.js'), 'utf8');
  ok(/pixelSelfCheck\(\)/.test(petSrc), 'pet.js 的 selfCheck 里调了 pixelSelfCheck（不然自检永远不跑）');
  ok(/require\('\.\/screen-probe'\)/.test(petSrc), 'pet.js 引了 screen-probe');
  ok(/hardRecover\('像素自检/.test(petSrc), '像素自检的最后一档修复是 hardRecover（表面僵死只有重建治得好）');
  ok(/pixel:\s*lastPixelProbe/.test(petSrc), 'diag() 暴露最近一次像素探测结果（用户反馈「宠物没显示」时这就是证据）');
  ok(/petEnabled === false\)\s*return/.test(petSrc), '主人关了宠物时像素自检不动手');

  const mainSrc = fs.readFileSync(path.join(ROOT, 'src/main/main.js'), 'utf8');
  ok(/ballPixelWatch\(\)/.test(mainSrc), 'main.js 看门狗里给悬浮球接了像素自检（球和宠物是同一种病）');
  ok(/createBallWindow\(\)/.test(mainSrc), '悬浮球失守的修复是重建窗口');

  const spSrc = fs.readFileSync(path.join(ROOT, 'src/main/screen-probe.js'), 'utf8');
  ok(/isVisible\(\)/.test(spSrc) && /getDisplayMatching/.test(spSrc), 'screen-probe 用真实窗口几何抓屏（不是拍脑袋）');
}

// ---------------- 汇总 ----------------
console.log(`\n==============================================`);
console.log(`像素级自检：通过 ${pass} / ${pass + fails.length}`);
if (fails.length) {
  console.log('\n失败项：');
  fails.forEach((f) => console.log('  ✗ ' + f));
  process.exit(1);
}
