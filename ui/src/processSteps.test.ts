import test from 'node:test'
import assert from 'node:assert/strict'
import { buildToolStep, finalizeStepText, lineDiff, shortPath } from './processSteps.ts'

test('shortPath 统一分隔符并保留末两级', () => {
  assert.equal(shortPath('E:\\agent\\小问\\XiaoWenRust\\ui\\src\\App.vue'), 'src/App.vue')
  assert.equal(shortPath('/a/b/c.txt'), 'b/c.txt')
})

test('lineDiff 按行统计新增与删除', () => {
  assert.deepEqual(lineDiff('a\nb\nc\n', 'a\nc\nd\ne\n'), { added: 2, removed: 1 })
  assert.deepEqual(lineDiff('', 'x\ny'), { added: 2, removed: 0 })
  assert.deepEqual(lineDiff('x\r\ny\r\n', 'x\ny\n'), { added: 0, removed: 0 })
})

test('edit_file 生成动作、路径与 diff 统计', () => {
  const step = buildToolStep(
    'edit_file',
    'E:\\agent\\小问\\XiaoWenRust\\ui\\src\\App.vue',
    { old_string: 'a\nb\n', new_string: 'a\nc\nd\n' },
    true,
    '已替换 1 处（2 → 3 字符）',
    'call-1',
  )
  assert.equal(step.action, 'edit')
  assert.equal(step.label, '编辑')
  assert.equal(step.target, 'src/App.vue')
  assert.equal(step.added, 2)
  assert.equal(step.removed, 1)
  assert.equal(step.callId, 'call-1')
  assert.match(step.text, /编辑 src\/App\.vue \+2 -1/)
})

test('失败步骤保留原始报错为可折叠详情', () => {
  const step = buildToolStep(
    'list_dir',
    'E:\\not-exist',
    undefined,
    false,
    '列目录失败：系统找不到指定的路径。(os error 3)',
    'call-2',
  )
  assert.equal(step.action, 'list')
  assert.equal(step.ok, false)
  assert.equal(step.detail, '列目录失败：系统找不到指定的路径。(os error 3)')
  assert.match(step.text, /^未能列目录/)
})

test('读取与命令操作在 summary 缺失时从参数兜底显示目标', () => {
  const read = buildToolStep(
    'read_file',
    undefined,
    { path: 'E:\\agent\\小问\\XiaoWenRust\\src\\core\\agent_state.rs' },
    true,
    '1: ...',
    'call-r',
  )
  assert.equal(read.action, 'read')
  assert.equal(read.label, '读取')
  assert.equal(read.target, 'core/agent_state.rs')
  assert.match(read.text, /读取 core\/agent_state\.rs/)

  const run = buildToolStep(
    'exec_command',
    undefined,
    { command: 'cargo test --lib' },
    true,
    'test result: ok',
    'call-e',
  )
  assert.equal(run.target, 'cargo test --lib')
  assert.match(run.text, /执行命令 cargo test --lib/)
})

test('finalizeStepText 在补齐 diff 后同步刷新摘要文案', () => {
  const step = buildToolStep('edit_file', 'src/App.vue', undefined, true)
  assert.equal(step.added, undefined)
  step.added = 64
  step.removed = 0
  finalizeStepText(step, true)
  assert.equal(step.text, '编辑 src/App.vue +64')
})
