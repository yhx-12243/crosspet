// Claude Code 增强版 mod 的额度（integrations/claude-code/mod/hooks/register.ts 的 quotaOf）：node --test tests/claude_mod_quota.test.mjs
// node 直接剥掉 TypeScript 的类型来跑；register.ts 只有 import type，不需要 Claude Code 的运行环境
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { quotaOf } from '../integrations/claude-code/mod/hooks/register.ts'

const require = createRequire(import.meta.url)
const { formatWindows } = require('../app/web/agy-quota.js')

test('quotaOf 只输出结构化 bars（不含 text/low），由网页层统一排版', () => {
  const q = quotaOf([{ kind: 'five_hour', percentUsed: 9, resetsAt: '2026-10-21T05:00:00Z' }, { kind: 'seven_day', percentUsed: 41 }])
  assert.deepEqual(q, { bars: [{ label: '5小时', left: 0.91, reset: 1792558800 }, { label: '本周', left: 0.59 }] })
  assert.equal('text' in q, false)
  assert.equal('low' in q, false)
  const v = formatWindows(q.bars, 1792550000)
  assert.deepEqual(v.items, [{ label: '5小时', pct: 91 }, { label: '本周', pct: 59 }])
  assert.equal(v.low, false)
})

test('不显示的种类不进 bars；花费也是一条，前端正确判定 low', () => {
  const q = quotaOf([{ kind: 'opus_weekly', percentUsed: 50 }, { kind: 'spend_limit', percentUsed: 95 }])
  assert.deepEqual(q, { bars: [{ label: '花费', left: 0.05 }] })
  const v = formatWindows(q.bars, 1792550000)
  assert.deepEqual(v.items, [{ label: '花费', pct: 5 }])
  assert.equal(v.low, true)
})

test('全部过滤掉时返回 null', () => {
  assert.equal(quotaOf([{ kind: 'opus_weekly', percentUsed: 50 }]), null)
})
