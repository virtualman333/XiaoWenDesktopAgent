import test from 'node:test'
import assert from 'node:assert/strict'
import { moveModel, sortModels } from './models.ts'

test('已排序模型在前，新增模型按字典序追加', () => {
  assert.deepEqual(
    sortModels(['b', 'c', 'a'], ['c', 'a']),
    ['c', 'a', 'b'],
  )
})

test('排序中的失效模型自动忽略', () => {
  assert.deepEqual(
    sortModels(['a', 'b'], ['b', 'gone', 'a']),
    ['b', 'a'],
  )
})

test('上移与下移调整顺序，越界不变', () => {
  const order = ['a', 'b', 'c']
  assert.deepEqual(moveModel(order, 'c', -1), ['a', 'c', 'b'])
  assert.deepEqual(moveModel(order, 'a', 1), ['b', 'a', 'c'])
  assert.equal(moveModel(order, 'a', -1), order)
  assert.equal(moveModel(order, 'z', 1), order)
})
