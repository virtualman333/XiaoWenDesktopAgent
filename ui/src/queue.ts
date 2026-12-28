import type { ChatMessageUi, QueuedTask, UiChatMessage } from './types'

/** 普通入队追加到队尾；插话插入队首，优先于其他待执行项。 */
export function insertTask(
  queue: QueuedTask[],
  task: QueuedTask,
  interrupt: boolean,
): QueuedTask[] {
  return interrupt ? [task, ...queue] : [...queue, task]
}

/** 删除待执行项（正在生成的 activeTask 不在队列里，因此不可删）。 */
export function removeTask(queue: QueuedTask[], id: string): QueuedTask[] {
  return queue.filter((t) => t.id !== id)
}

/** 上移 / 下移；越界时原样返回。 */
export function moveTask(queue: QueuedTask[], id: string, delta: number): QueuedTask[] {
  const idx = queue.findIndex((t) => t.id === id)
  const next = idx + delta
  if (idx < 0 || next < 0 || next >= queue.length) return queue
  const out = queue.slice()
  const [task] = out.splice(idx, 1)
  out.splice(next, 0, task)
  return out
}

/** 把队列中的某项提升为插话：移到队首并标记 interrupt。 */
export function promoteInterrupt(queue: QueuedTask[], id: string): QueuedTask[] {
  const idx = queue.findIndex((t) => t.id === id)
  if (idx < 0) return queue
  const out = queue.slice()
  const [task] = out.splice(idx, 1)
  out.unshift({ ...task, interrupt: true })
  return out
}

/**
 * 构造某任务发起请求时的会话历史：取该任务 assistant 占位之前的全部非空文本消息。
 * 队列串行执行时，前序任务已完成的 assistant 回复就在其中，因此上下文天然连续。
 */
export function buildHistory(
  messages: ChatMessageUi[],
  assistantMessageId: string,
): UiChatMessage[] {
  const idx = messages.findIndex((m) => m.id === assistantMessageId)
  return messages
    .slice(0, idx < 0 ? undefined : idx)
    .filter((m) => !!m.text.trim())
    .map((m) => ({ role: m.role, text: m.text }))
}
