import { WebviewWindow } from '@tauri-apps/api/webviewWindow'
import { getCurrentWindow, LogicalPosition, LogicalSize } from '@tauri-apps/api/window'
import { emit } from '@tauri-apps/api/event'
import { api } from './api'
import petUrl from './assets/pet.png'
import './pet.css'

const root = document.getElementById('pet')!
void api.petLoaded().catch(() => {})

const stage = document.createElement('div')
stage.className = 'pet-stage'
stage.innerHTML = `<img class="pet-img" src="${petUrl}" alt="小问宠物" draggable="false" />`
root.appendChild(stage)

const menu = document.createElement('div')
menu.className = 'pet-menu'
menu.style.display = 'none'
root.appendChild(menu)

type PetCfg = {
  petSize: number
  petOpacity: number
  petTop: boolean
  petWalk: boolean
}

let cfg: PetCfg = { petSize: 120, petOpacity: 1, petTop: true, petWalk: false }

function applyConfig() {
  const win = getCurrentWindow()
  const size = Math.max(72, Math.min(220, Number(cfg.petSize) || 120))
  void win.setSize(new LogicalSize(size, size))
  void win.setAlwaysOnTop(!!cfg.petTop)
  const img = document.querySelector<HTMLImageElement>('.pet-img')
  img?.classList.toggle('walking', !!cfg.petWalk)
  if (img) img.style.opacity = String(Math.max(0.3, Math.min(1, Number(cfg.petOpacity) || 1)))
}

async function savePatch(patch: Record<string, unknown>) {
  cfg = { ...cfg, ...patch } as PetCfg
  applyConfig()
  await api.setConfig(patch)
}

function showMenu(x: number, y: number) {
  menu.innerHTML = `
    <button data-act="main">显示主面板 <span style="color:#8a8a93">↗</span></button>
    <button data-act="walk">${cfg.petWalk ? '✓ ' : ''}散步</button>
    <button data-act="top">${cfg.petTop ? '✓ ' : ''}置顶</button>
    <div class="sep"></div>
    <button data-act="size:90">小一点 (90)</button>
    <button data-act="size:120">标准 (120)</button>
    <button data-act="size:160">大一点 (160)</button>
    <button data-act="opacity">透明度 ${Math.round((cfg.petOpacity ?? 1) * 100)}%</button>
    <div class="sep"></div>
    <button data-act="hide" class="danger">隐藏宠物</button>
  `
  menu.style.left = `${Math.max(4, Math.min(x, window.innerWidth - 168))}px`
  menu.style.top = `${Math.max(4, Math.min(y, window.innerHeight - 250))}px`
  menu.style.display = 'block'
}

menu.addEventListener('click', async (e) => {
  const btn = (e.target as HTMLElement).closest('button')
  const act = btn?.dataset.act
  menu.style.display = 'none'
  if (!act) return
  if (act === 'main') {
    const main = await WebviewWindow.getByLabel('main')
    await main?.show()
    await main?.setFocus()
  } else if (act === 'walk') {
    await savePatch({ petWalk: !cfg.petWalk })
  } else if (act === 'top') {
    await savePatch({ petTop: !cfg.petTop })
  } else if (act.startsWith('size:')) {
    await savePatch({ petSize: Number(act.split(':')[1]) })
  } else if (act === 'opacity') {
    const next = cfg.petOpacity >= 1 ? 0.75 : cfg.petOpacity >= 0.75 ? 0.5 : 1
    await savePatch({ petOpacity: next })
  } else if (act === 'hide') {
    await savePatch({ petEnabled: false })
    await getCurrentWindow().hide()
  }
})

// 自实现拖拽：不依赖 data-tauri-drag-region，透明无边框窗口上稳定可用
let dragging = false
let moved = false
let startX = 0
let startY = 0
let baseX = 0
let baseY = 0

stage.addEventListener('mousedown', async (e) => {
  if (e.button !== 0) return
  dragging = true
  moved = false
  startX = e.screenX
  startY = e.screenY
  const pos = await getCurrentWindow().outerPosition().catch(() => null)
  baseX = pos?.x ?? 0
  baseY = pos?.y ?? 0
})

window.addEventListener('mousemove', (e) => {
  if (!dragging) return
  const dx = e.screenX - startX
  const dy = e.screenY - startY
  if (!moved && Math.hypot(dx, dy) < 4) return
  moved = true
  const ratio = window.devicePixelRatio || 1
  void getCurrentWindow()
    .setPosition(new LogicalPosition(baseX / ratio + dx / ratio, baseY / ratio + dy / ratio))
    .catch(() => {})
})

window.addEventListener('mouseup', async () => {
  if (!dragging) return
  dragging = false
  if (moved) return
  const main = await WebviewWindow.getByLabel('main')
  await main?.show()
  await main?.setFocus()
  await emit('pet-click', { ts: Date.now() })
})

stage.addEventListener('contextmenu', (e) => {
  e.preventDefault()
  showMenu(e.clientX, e.clientY)
})

document.addEventListener('click', (e) => {
  if (menu.style.display === 'block' && !(e.target as HTMLElement).closest('.pet-menu')) {
    menu.style.display = 'none'
  }
})

async function init() {
  const boot = await api.bootstrap()
  const c = boot.config
  cfg = {
    petSize: typeof c.petSize === 'number' ? c.petSize : 120,
    petOpacity: typeof c.petOpacity === 'number' ? c.petOpacity : 1,
    petTop: typeof c.petTop === 'boolean' ? c.petTop : true,
    petWalk: typeof c.petWalk === 'boolean' ? c.petWalk : false,
  }
  applyConfig()
  if (c.petEnabled !== false) {
    await getCurrentWindow().show().catch(() => {})
  }
}

void init()
