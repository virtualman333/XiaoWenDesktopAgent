import type { ProcessStep, StepAction } from './types'

interface ActionSpec {
  action: StepAction
  label: string
}

const TOOL_ACTIONS: Record<string, ActionSpec> = {
  read_file: { action: 'read', label: '读取' },
  write_file: { action: 'write', label: '写入' },
  edit_file: { action: 'edit', label: '编辑' },
  list_dir: { action: 'list', label: '列目录' },
  search_files: { action: 'search', label: '搜索' },
  exec_command: { action: 'run', label: '执行命令' },
  screenshot: { action: 'screenshot', label: '截屏' },
  get_system_info: { action: 'system', label: '获取系统信息' },
  todo_write: { action: 'todo', label: '更新任务清单' },
  todo_read: { action: 'todo', label: '读取任务清单' },
}

export function shortPath(s: string): string {
  return s.replace(/\\/g, '/').split('/').filter(Boolean).slice(-2).join('/')
}

function splitLines(s: string): string[] {
  const normalized = s.replace(/\r\n/g, '\n')
  const lines = normalized.split('\n')
  if (lines.length && lines.at(-1) === '') lines.pop()
  return lines
}

export function lineDiff(oldText: string, newText: string): { added: number; removed: number } {
  const oldLines = splitLines(oldText)
  const newLines = splitLines(newText)
  const pool = new Map<string, number>()
  for (const line of oldLines) pool.set(line, (pool.get(line) ?? 0) + 1)
  let added = 0
  for (const line of newLines) {
    const count = pool.get(line) ?? 0
    if (count > 0) pool.set(line, count - 1)
    else added += 1
  }
  let removed = 0
  for (const count of pool.values()) removed += count
  return { added, removed }
}

export interface ToolStepMeta {
  action: StepAction
  label: string
  target?: string
  added?: number
  removed?: number
  detail?: string
}

/** 文件与命令操作的目标展示：summary 缺失时从 args.path / args.command 兜底。 */
export function resolveStepTarget(
  name: string,
  summary?: string,
  args?: Record<string, unknown>,
): string | undefined {
  const pathArg = typeof args?.path === 'string' ? (args.path as string) : undefined
  const commandArg = typeof args?.command === 'string' ? (args.command as string) : undefined
  const spec = TOOL_ACTIONS[name]
  if (spec?.action === 'run') {
    const raw = (summary || commandArg || '').replace(/\s+/g, ' ').trim()
    return raw ? raw.slice(0, 120) : undefined
  }
  const raw = summary || pathArg
  if (!raw) return undefined
  return shortPath(raw).slice(0, 100)
}

export function toolStepMeta(
  name: string,
  summary?: string,
  args?: Record<string, unknown>,
  ok?: boolean,
  output?: string,
): ToolStepMeta {
  const spec = TOOL_ACTIONS[name] ?? { action: 'run' as StepAction, label: `执行 ${name}` }
  const meta: ToolStepMeta = {
    action: spec.action,
    label: spec.label,
    target: resolveStepTarget(name, summary, args),
  }
  const str = (key: string) =>
    typeof args?.[key] === 'string' ? (args[key] as string) : undefined

  if (spec.action === 'write') {
    const content = str('content')
    if (content !== undefined) {
      meta.added = splitLines(content).length
      meta.removed = 0
    }
    const chars = output?.match(/（(\d+) 字符）/)?.[1]
    if (chars && meta.added === undefined) meta.detail = `写入 ${chars} 字符`
  } else if (spec.action === 'edit') {
    const oldText = str('old_string')
    const newText = str('new_string')
    if (oldText !== undefined && newText !== undefined) {
      const diff = lineDiff(oldText, newText)
      meta.added = diff.added
      meta.removed = diff.removed
    }
    const replaced = output?.match(/已替换 (\d+) 处/)?.[1]
    if (replaced && meta.added === undefined) meta.detail = `替换 ${replaced} 处`
  }

  if (ok === false && output) meta.detail = output.trim().slice(0, 400)
  return meta
}

export function formatStepText(meta: ToolStepMeta, ok?: boolean): string {
  const verb = ok === false ? '未能' : ''
  const parts = [`${verb}${meta.label}`]
  if (meta.target) parts.push(meta.target)
  const diff: string[] = []
  if (meta.added !== undefined && meta.added > 0) diff.push(`+${meta.added}`)
  if (meta.removed !== undefined && meta.removed > 0) diff.push(`-${meta.removed}`)
  if (diff.length) parts.push(...diff)
  return parts.join(' ')
}

export function finalizeStepText(step: Omit<ProcessStep, 'ts'>, ok?: boolean): void {
  const meta: ToolStepMeta = {
    action: step.action ?? 'run',
    label: step.label ?? '',
    target: step.target,
    added: step.added,
    removed: step.removed,
    detail: step.detail,
  }
  step.text = formatStepText(meta, ok)
}

export function buildToolStep(
  name: string,
  summary?: string,
  args?: Record<string, unknown>,
  ok?: boolean,
  output?: string,
  callId?: string,
): Omit<ProcessStep, 'ts'> {
  const meta = toolStepMeta(name, summary, args, ok, output)
  return {
    kind: 'tool',
    text: formatStepText(meta, ok),
    ok,
    action: meta.action,
    label: meta.label,
    target: meta.target,
    added: meta.added,
    removed: meta.removed,
    detail: meta.detail,
    callId,
    summary,
  }
}
