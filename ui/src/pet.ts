import { WebviewWindow } from '@tauri-apps/api/webviewWindow'
import { getCurrentWindow, LogicalSize } from '@tauri-apps/api/window'
import { emit } from '@tauri-apps/api/event'
import { api } from './api'
import './pet.css'

const root = document.getElementById('pet')!
void api.petLoaded().catch(() => {})

const PENGUIN_SVG = `
<svg viewBox="0 0 140 140" xmlns="http://www.w3.org/2000/svg" class="penguin" id="penguin">
  <ellipse cx="70" cy="128" rx="34" ry="7" fill="rgba(0,0,0,0.12)" />
  <ellipse cx="48" cy="124" rx="14" ry="8" fill="#F5A623" />
  <ellipse cx="92" cy="124" rx="14" ry="8" fill="#F5A623" />
  <ellipse cx="70" cy="76" rx="45" ry="52" fill="#2C3345" />
  <ellipse cx="70" cy="86" rx="33" ry="39" fill="#FFFFFF" />
  <ellipse cx="70" cy="38" rx="35" ry="31" fill="#2C3345" />
  <ellipse class="eye" cx="57" cy="38" rx="5" ry="6" fill="#FFFFFF" />
  <ellipse class="eye" cx="83" cy="38" rx="5" ry="6" fill="#FFFFFF" />
  <circle cx="58" cy="39" r="2.6" fill="#1F2430" />
  <circle cx="84" cy="39" r="2.6" fill="#1F2430" />
  <path d="M63 49 L70 56 L77 49 Z" fill="#F5A623" />
  <path d="M36 64 Q70 76 104 64 L101 75 Q70 87 39 75 Z" fill="#7166F0" />
  <circle cx="70" cy="74" r="9" fill="#FFFFFF" />
  <text x="70" y="78" text-anchor="middle" font-size="10" font-weight="700" fill="#7166F0">问</text>
  <ellipse cx="31" cy="82" rx="8" ry="19" transform="rotate(18 31 82)" fill="#2C3345" />
  <ellipse cx="109" cy="82" rx="8" ry="19" transform="rotate(-18 109 82)" fill="#2C3345" />
</svg>`

const stage = document.createElement('div')
stage.className = 'pet-stage'
stage.setAttribute('data-tauri-drag-region', '')
stage.innerHTML = PENGUIN_SVG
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
  const penguin = document.getElementById('penguin')
  penguin?.classList.toggle('walking', !!cfg.petWalk)
  if (penguin) penguin.style.opacity = String(Math.max(0.3, Math.min(1, Number(cfg.petOpacity) || 1)))
}

async function savePatch(patch: Record<string, unknown>) {
  cfg = { ...cfg, ...patch } as PetCfg
  applyConfig()
  await api.setConfig(patch)
}

function showMenu(x: number, y: number) {
  menu.innerHTML = `
    <button data-act="main">显示主面板 <span class="hint">↗</span></button>
    <button data-act="walk">${cfg.petWalk ? '✓ ' : ''}散步</button>
    <button data-act="top">${cfg.petTop ? '✓ ' : ''}置顶</button>
    <div class="sep"></div>
    <button data-act="size:90">小 (90)</button>
    <button data-act="size:120">中 (120)</button>
    <button data-act="size:160">大 (160)</button>
    <button data-act="opacity">透明度 ${Math.round((cfg.petOpacity ?? 1) * 100)}%</button>
    <div class="sep"></div>
    <button data-act="hide" class="danger">隐藏宠物</button>
  `
  menu.style.left = `${Math.min(x, window.innerWidth - 160)}px`
  menu.style.top = `${Math.min(y, window.innerHeight - 240)}px`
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

stage.addEventListener('contextmenu', (e) => {
  e.preventDefault()
  showMenu(e.clientX, e.clientY)
})

document.addEventListener('click', (e) => {
  if (menu.style.display === 'block' && !(e.target as HTMLElement).closest('.pet-menu')) {
    menu.style.display = 'none'
  }
})

stage.addEventListener('click', () => {
  void (async () => {
    const main = await WebviewWindow.getByLabel('main')
    await main?.show()
    await main?.setFocus()
    await emit('pet-click', { ts: Date.now() })
  })()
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
