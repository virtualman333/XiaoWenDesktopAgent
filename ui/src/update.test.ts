import test from 'node:test'
import assert from 'node:assert/strict'
import { decideUpdate } from './update.ts'

const config = {
  autoUpdate: true,
  autoUpdateSilent: true,
  autoUpdateNotify: true,
  autoUpdateInstallWhenIdle: true,
  autoUpdatePrerelease: false,
  autoUpdateInstallOnQuit: true,
}

test('默认配置：自动检查，发现更新时提示而不静默安装', () => {
  assert.deepEqual(decideUpdate(config), {
    shouldCheck: true,
    autoInstall: false,
    manual: false,
  })
})

test('静默 + 不通知 + 空闲安装：自动检查并静默安装', () => {
  assert.equal(
    decideUpdate({ ...config, autoUpdateSilent: true, autoUpdateNotify: false }).autoInstall,
    true,
  )
})

test('关闭自动更新后仍允许手动检查', () => {
  assert.deepEqual(decideUpdate({ ...config, autoUpdate: false }), {
    shouldCheck: false,
    autoInstall: false,
    manual: false,
  })
  assert.deepEqual(decideUpdate({ ...config, autoUpdate: false }, true), {
    shouldCheck: true,
    autoInstall: false,
    manual: true,
  })
})
