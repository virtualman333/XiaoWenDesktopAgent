import test from 'node:test'
import assert from 'node:assert/strict'
import {
  buildHistory,
  insertTask,
  moveTask,
  promoteInterrupt,
  removeTask,
} from './queue.ts'
import type { ChatMessageUi, QueuedTask } from './types.ts'

const task = (id: string, text: string, interrupt = false): QueuedTask => ({
  id,
  sessionId: 's1',
  mode: 'task',
  text,
  attachments: [],
  userMessageId: `u-${id}`,
  assistantMessageId: `a-${id}`,
  interrupt,
})

test('普通多发按 FIFO 入队，插话插到队首', () => {
  let q: QueuedTask[] = []
  q = insertTask(q, task('1', '第一条'), false)
  q = insertTask(q, task('2', '第二条'), false)
  q = insertTask(q, task('3', '插话'), true)
  assert.deepEqual(q.map((t) => t.id), ['3', '1', '2'])
})

test('删除与排序只作用于待执行队列', () => {
  const q = [task('1', '一'), task('2', '二'), task('3', '三')]
  assert.deepEqual(removeTask(q, '2').map((t) => t.id), ['1', '3'])
  assert.deepEqual(moveTask(q, '3', -1).map((t) => t.id), ['1', '3', '2'])
  assert.deepEqual(moveTask(q, '1', -1).map((t) => t.id), ['1', '2', '3'])
  assert.deepEqual(moveTask(q, '3', 1).map((t) => t.id), ['1', '2', '3'])
})

test('队列项提升为插话会移到队首并标记', () => {
  const q = [task('1', '一'), task('2', '二'), task('3', '三')]
  const next = promoteInterrupt(q, '3')
  assert.deepEqual(next.map((t) => t.id), ['3', '1', '2'])
  assert.equal(next[0].interrupt, true)
  assert.equal(q[2].interrupt, false)
})

test('引导对话上下文连续：前序 assistant 回复自动进入下一条历史', () => {
  const messages: ChatMessageUi[] = [
    { id: 'u1', role: 'user', text: '先分析', attachments: [] },
    { id: 'a1', role: 'assistant', text: '分析完成：A、B', attachments: [] },
    { id: 'u2', role: 'user', text: '再总结', attachments: [] },
    { id: 'a2', role: 'assistant', text: '', attachments: [] },
    { id: 'u3', role: 'user', text: '插话', attachments: [] },
    { id: 'a3', role: 'assistant', text: '', attachments: [] },
  ]
  assert.deepEqual(buildHistory(messages, 'a2'), [
    { role: 'user', text: '先分析' },
    { role: 'assistant', text: '分析完成：A、B' },
    { role: 'user', text: '再总结' },
  ])
  assert.deepEqual(buildHistory(messages, 'a3'), [
    { role: 'user', text: '先分析' },
    { role: 'assistant', text: '分析完成：A、B' },
    { role: 'user', text: '再总结' },
    { role: 'user', text: '插话' },
  ])
})
