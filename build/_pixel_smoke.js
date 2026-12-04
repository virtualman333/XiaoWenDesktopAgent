/**
 * 像素自检 · 本地真机冒烟（不进 CI）—— node build/_run-electron.mjs build/_pixel_smoke.js
 *
 * 在真机上建一个真的宠物窗口（加载真 pet.html），然后：
 *   1) 用 screen-probe 的真实抓屏链路探测它 → 期望 onScreen: true
 *   2) 拿一个「瞎编的屏幕外矩形」探测 → 期望结论不炸（null 或 false）
 *   3) 顺手截一张宠物窗口自己的渲染结果存盘，肉眼确认宠物画出来了
 */
delete process.env.ELECTRON_RUN_AS_NODE;
const { app, BrowserWindow, screen } = require('electron');
const path = require('path');

app.commandLine.appendSwitch('disable-gpu');
app.commandLine.appendSwitch('no-sandbox');
const os = require('os');
const fs = require('fs');
app.setPath('userData', path.join(os.tmpdir(), 'xw-pixel-smoke-' + Date.now()));

const probe = require('../src/main/screen-probe.js');

app.whenReady().then(async () => {
  const { workArea } = screen.getPrimaryDisplay();
  const win = new BrowserWindow({
    width: 240,
    height: 250,
    x: workArea.x + 80,
    y: workArea.y + workArea.height - 256,
    frame: false,
    transparent: true,
    resizable: false,
    skipTaskbar: true,
    alwaysOnTop: true,
    show: false,
    webPreferences: { contextIsolation: true, nodeIntegration: false, backgroundThrottling: false }
  });
  await win.loadFile(path.join(__dirname, '../dist/pet.html'));
  await new Promise((r) => setTimeout(r, 1200));
  win.show();

  // 0) 宠物自己画了什么（肉眼核对用）
  const shot = await win.webContents.capturePage();
  fs.writeFileSync(path.join(__dirname, '_pixel_smoke_pet.png'), shot.toPNG());

  // 1) 探测真窗口
  const [x, y] = win.getPosition();
  const [w, h] = win.getSize();
  const r1 = await probe.probeRegion({ x, y, width: w, height: h });
  console.log('真窗口探测：', JSON.stringify(r1));

  // 2) 探测一个屏幕外的瞎矩形（那块区域没有动画 → 期望 false 或 null，绝不该 true）
  const r2 = await probe.probeRegion({ x: workArea.x + 10, y: workArea.y + 10, width: 160, height: 90 });
  console.log('空白区域探测：', JSON.stringify(r2));

  // 3) watcher 全链路：探测命中时不动手
  const w2 = probe.createWatcher({
    getWindow: () => win,
    probe: probe.windowProbe(win),
    repairs: [async () => console.log('!! 不该执行修复')],
    cooldownMs: 1000
  });
  const r3 = await w2.tick();
  console.log('watcher tick：', JSON.stringify(r3));

  const pass = r1.onScreen === true && r3.onScreen === true && r2.onScreen !== true;
  console.log(pass ? '\n冒烟通过' : '\n冒烟失败');
  app.exit(pass ? 0 : 1);
});
