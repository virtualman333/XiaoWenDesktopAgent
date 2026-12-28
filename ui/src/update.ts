import { check, type Update } from '@tauri-apps/plugin-updater'

export interface UpdateDecision {
  shouldCheck: boolean
  autoInstall: boolean
  manual: boolean
}

function bool(cfg: Record<string, unknown>, key: string, fallback: boolean): boolean {
  const v = cfg[key]
  return typeof v === 'boolean' ? v : fallback
}

/** 依据 config.json 中的 autoUpdate* 开关决定检查与安装策略。 */
export function decideUpdate(
  cfg: Record<string, unknown>,
  manual = false,
): UpdateDecision {
  const enabled = bool(cfg, 'autoUpdate', true)
  const silent = bool(cfg, 'autoUpdateSilent', true)
  const notify = bool(cfg, 'autoUpdateNotify', true)
  const installWhenIdle = bool(cfg, 'autoUpdateInstallWhenIdle', true)
  return {
    shouldCheck: manual || enabled,
    autoInstall: !manual && enabled && silent && installWhenIdle && !notify,
    manual,
  }
}

export async function checkForUpdate(): Promise<Update | null> {
  try {
    return await check({ timeout: 8000 })
  } catch {
    return null
  }
}
