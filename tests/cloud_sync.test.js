const test = require('node:test')
const assert = require('node:assert/strict')
const CS = require('../app/web/cloud-sync.js')

const WIN = { id: 'win-1', name: 'WinPC', platform: 'windows' }
const MAC = { id: 'mac-1', name: 'MacBook', platform: 'mac' }

function remoteFromFiles(files) {
  const gist = {
    public: false,
    files: Object.fromEntries(Object.entries(files).map(([name, content]) => [name, { content }])),
  }
  return CS.parseRemoteGist(gist)
}

function makeWinLocal() {
  return {
    notebook: {
      v: 1, installedAt: 1000, liveSince: 1000, backfilled: true,
      chars: {
        gpt: {
          firstMet: 1000, minutes: 120, rounds: 10, workMs: 300000, longestMs: 50000,
          busiest: { date: '2026-12-20', rounds: 6 },
          days: { '2026-12-20': 6, '2026-12-21': 4 },
          pats: 8, pokes: 2, angry: 1, before: 3, lastTs: 2000, lastEnd: 5000,
          nightHour: null, milestones: { round1: '2026-12-20' },
        },
      },
      pairs: { 'claude+gpt': { first: 2000, minutes: 20, last: 5000, lv: 1 } },
      chats: [{ t: 100, lines: [['gpt', 'hi']] }],
      events: [{ day: '2026-12-20', kind: 'chat', owner: 'gpt', friend: 'claude', q: 'hi' }],
      rewards: { work: { ms: 2_400_000, got: 1, day: '2026-12-20', n: 1 }, pets: { gpt: ['round1'] } },
    },
    cards: {
      v: 1,
      packs: { got: 5, used: 2 },
      petPacks: { gpt: { got: 2, used: 1 } },
      dust: { got: 120, used: 50 },
      gift: 500,
      bonus: { all: 1, pets: { gpt: 1 } },
      claims: { day: '2026-12-20', n: 2, last: 10000 },
      sets: { s1: { owned: { 'gpt-1': 2, 'claude-1': 1 } } },
    },
    friendship: {
      'claude+gpt': { points: 40, day: '2026-12-20', today: 5, lastCowork: 9000, giftShown: true },
    },
    settings: {
      names: { gpt: '小G' },
      randomOutfit: true,
      language: 'zh-Hans',
      codexBin: 'C:\\secret\\codex.exe',
      hideHotkey: 'Ctrl+Shift+H',
    },
  }
}

function makeMacLocal() {
  return {
    notebook: {
      v: 1, installedAt: 500, liveSince: 600, backfilled: false,
      chars: {
        gpt: {
          firstMet: 500, minutes: 80, rounds: 7, workMs: 200000, longestMs: 90000,
          busiest: { date: '2026-12-20', rounds: 5 },
          days: { '2026-12-20': 5, '2026-12-22': 2 },
          pats: 4, pokes: 1, angry: 0, before: 1, lastTs: 3000, lastEnd: 8000,
          nightHour: 2, milestones: { round1: '2026-12-19', night: '2026-12-22' },
        },
        gemini: {
          firstMet: 700, minutes: 30, rounds: 3, workMs: 60000, longestMs: 20000,
          busiest: { date: '2026-12-22', rounds: 3 },
          days: { '2026-12-22': 3 },
          pats: 2, pokes: 0, angry: 0, before: 0, lastTs: 3000, lastEnd: 7000,
          nightHour: null, milestones: {},
        },
      },
      pairs: { 'claude+gpt': { first: 1500, minutes: 15, last: 9000, lv: 2 } },
      chats: [{ t: 200, lines: [['gemini', 'yo']] }],
      events: [{ day: '2026-12-22', kind: 'chat', owner: 'gemini', friend: 'gpt', q: 'yo' }],
      rewards: { work: { ms: 1_800_000, got: 0, day: '2026-12-22', n: 1 }, pets: { gpt: ['night'] } },
    },
    cards: {
      v: 1,
      packs: { got: 4, used: 1 },
      petPacks: { gpt: { got: 1, used: 0 } },
      dust: { got: 80, used: 0 },
      gift: 500,
      bonus: { all: 0, pets: { gpt: 1 } },
      claims: { day: '2026-12-22', n: 1, last: 20000 },
      sets: { s1: { owned: { 'gpt-1': 1, 'gemini-1': 3 } } },
    },
    friendship: {
      'claude+gpt': { points: 25, day: '2026-12-22', today: 3, lastCowork: 12000 },
      'gemini+gpt': { points: 18, day: '2026-12-22', today: 2, lastCowork: 11000 },
    },
    settings: {
      names: { gpt: 'GPT-Mac' },
      quotaStyle: 'bars',
      language: 'en',
      appTargets: { gpt: { path: '/Applications/ChatGPT.app' } },
    },
  }
}

test('first-time multi-device merge is lossless and never doubles gift', () => {
  const win1 = CS.computeSync({ local: makeWinLocal(), remote: null, cursor: null, device: WIN, syncSettings: true, nowMs: 1000 })
  assert.equal(win1.changedRemote, true)
  const remoteAfterWin = remoteFromFiles(win1.nextRemoteFiles)

  const mac1 = CS.computeSync({ local: makeMacLocal(), remote: remoteAfterWin, cursor: null, device: MAC, syncSettings: true, nowMs: 2000 })
  const m = mac1.mergedLocal

  // Notebook sums across devices, min firstMet, max longestMs, union milestones & rewards
  assert.equal(m.notebook.installedAt, 500)
  assert.equal(m.notebook.chars.gpt.rounds, 17)
  assert.equal(m.notebook.chars.gpt.minutes, 200)
  assert.equal(m.notebook.chars.gpt.pats, 12)
  assert.equal(m.notebook.chars.gpt.firstMet, 500)
  assert.equal(m.notebook.chars.gpt.longestMs, 90000)
  assert.deepEqual(m.notebook.chars.gpt.busiest, { date: '2026-12-20', rounds: 11 })
  assert.equal(m.notebook.chars.gpt.days['2026-12-20'], 11)
  assert.equal(m.notebook.chars.gpt.milestones.round1, '2026-12-19')
  assert.equal(m.notebook.chars.gpt.milestones.night, '2026-12-22')
  assert.equal(m.notebook.chars.gemini.rounds, 3)
  assert.equal(m.notebook.pairs['claude+gpt'].minutes, 35)
  assert.equal(m.notebook.pairs['claude+gpt'].first, 1500)
  assert.equal(m.notebook.pairs['claude+gpt'].lv, 2)
  assert.equal(m.notebook.chats.length, 2)
  assert.equal(m.notebook.events.length, 2)
  // Rewards work ms carry: (1*3600k + 2400k) + 1800k = 7800k -> got 2, ms 600k
  assert.equal(m.notebook.rewards.work.got, 2)
  assert.equal(m.notebook.rewards.work.ms, 600_000)
  assert.deepEqual(m.notebook.rewards.pets.gpt, ['night', 'round1'])

  // Cards sum packs/dust/owned; gift stays 500 (never 1000); claims take latest
  assert.deepEqual(m.cards.packs, { got: 9, used: 3 })
  assert.deepEqual(m.cards.petPacks.gpt, { got: 3, used: 1 })
  assert.deepEqual(m.cards.dust, { got: 200, used: 50 })
  assert.equal(m.cards.gift, 500)
  assert.deepEqual(m.cards.claims, { day: '2026-12-22', n: 1, last: 20000 })
  assert.deepEqual(m.cards.sets.s1.owned, { 'gpt-1': 3, 'claude-1': 1, 'gemini-1': 3 })

  // Friendship sums points and ORs giftShown
  assert.equal(m.friendship['claude+gpt'].points, 65)
  assert.equal(m.friendship['claude+gpt'].giftShown, true)
  assert.equal(m.friendship['gemini+gpt'].points, 18)
})

test('repeated syncs are strictly idempotent', () => {
  const s1 = CS.computeSync({ local: makeWinLocal(), remote: null, cursor: null, device: WIN, nowMs: 1000 })
  const r1 = remoteFromFiles(s1.nextRemoteFiles)
  const s2 = CS.computeSync({ local: makeMacLocal(), remote: r1, cursor: null, device: MAC, nowMs: 2000 })
  const r2 = remoteFromFiles(s2.nextRemoteFiles)

  // Re-sync Mac with zero changes
  const macRepeat = CS.computeSync({ local: s2.mergedLocal, remote: r2, cursor: s2.nextCursor, device: MAC, nowMs: 3000 })
  assert.equal(macRepeat.changedLocal, false)
  assert.equal(macRepeat.changedRemote, false)
  assert.equal(macRepeat.mergedLocal.notebook.chars.gpt.rounds, 17)
  assert.equal(macRepeat.mergedLocal.cards.packs.got, 9)
  assert.equal(macRepeat.mergedLocal.friendship['claude+gpt'].points, 65)

  // Sync Win back to merged state, then repeat again
  const winBack = CS.computeSync({ local: s1.mergedLocal, remote: r2, cursor: s1.nextCursor, device: WIN, nowMs: 4000 })
  assert.equal(winBack.changedLocal, true)
  assert.equal(winBack.changedRemote, false)
  assert.equal(winBack.mergedLocal.notebook.chars.gpt.rounds, 17)
  assert.equal(winBack.mergedLocal.cards.sets.s1.owned['gemini-1'], 3)

  const r3 = remoteFromFiles(winBack.nextRemoteFiles)
  const winRepeat = CS.computeSync({ local: winBack.mergedLocal, remote: r3, cursor: winBack.nextCursor, device: WIN, nowMs: 5000 })
  assert.equal(winRepeat.changedLocal, false)
  assert.equal(winRepeat.changedRemote, false)
})

test('concurrent offline edits on both devices merge cleanly without losing either', () => {
  const s1 = CS.computeSync({ local: makeWinLocal(), remote: null, cursor: null, device: WIN, nowMs: 1000 })
  let remote = remoteFromFiles(s1.nextRemoteFiles)
  const s2 = CS.computeSync({ local: makeMacLocal(), remote, cursor: null, device: MAC, nowMs: 2000 })
  remote = remoteFromFiles(s2.nextRemoteFiles)

  // Win syncs to get merged baseline
  const winBase = CS.computeSync({ local: s1.mergedLocal, remote, cursor: s1.nextCursor, device: WIN, nowMs: 2500 })
  const macBase = s2

  // Both go offline and edit independently
  const winDirty = structuredClone(winBase.mergedLocal)
  winDirty.notebook.chars.gpt.rounds += 3
  winDirty.cards.dust.got += 50
  winDirty.friendship['claude+gpt'].points += 4

  const macDirty = structuredClone(macBase.mergedLocal)
  macDirty.notebook.chars.gpt.rounds += 5
  macDirty.cards.dust.got += 70
  macDirty.friendship['claude+gpt'].points += 6

  // Mac pushes first
  const macPush = CS.computeSync({ local: macDirty, remote, cursor: macBase.nextCursor, device: MAC, nowMs: 3000 })
  remote = remoteFromFiles(macPush.nextRemoteFiles)

  // Win pushes later against updated remote
  const winPush = CS.computeSync({ local: winDirty, remote, cursor: winBase.nextCursor, device: WIN, nowMs: 3100 })
  assert.equal(winPush.mergedLocal.notebook.chars.gpt.rounds, 17 + 3 + 5)
  assert.equal(winPush.mergedLocal.cards.dust.got, 200 + 50 + 70)
  assert.equal(winPush.mergedLocal.friendship['claude+gpt'].points, 65 + 4 + 6)
})

test('settings LWW respects whitelist and timestamps', () => {
  const win1 = CS.computeSync({ local: makeWinLocal(), remote: null, cursor: null, device: WIN, syncSettings: true, nowMs: 1000 })
  const r1 = remoteFromFiles(win1.nextRemoteFiles)
  assert.equal(r1.settings.values.codexBin, undefined)
  assert.equal(r1.settings.values.hideHotkey, undefined)
  assert.equal(r1.settings.values.randomOutfit, true)

  const mac1 = CS.computeSync({ local: makeMacLocal(), remote: r1, cursor: null, device: MAC, syncSettings: true, nowMs: 2000 })
  assert.equal(mac1.mergedLocal.settings.appTargets, undefined)
  assert.equal(mac1.mergedLocal.settings.randomOutfit, true)
  assert.equal(mac1.mergedLocal.settings.language, 'zh-Hans') // remote timestamp 1000 wins on first sync over un-timestamped local

  // Mac explicitly changes language later
  const macEdit = { ...mac1.mergedLocal, settings: { ...mac1.mergedLocal.settings, language: 'en' } }
  const mac2 = CS.computeSync({ local: macEdit, remote: remoteFromFiles(mac1.nextRemoteFiles), cursor: mac1.nextCursor, device: MAC, syncSettings: true, nowMs: 5000 })
  const win2 = CS.computeSync({ local: win1.mergedLocal, remote: remoteFromFiles(mac2.nextRemoteFiles), cursor: win1.nextCursor, device: WIN, syncSettings: true, nowMs: 4000 })
  assert.equal(win2.mergedLocal.settings.language, 'en')
})

test('gist helpers filter secret gists, report truncated files, and tolerate corrupt JSON', () => {
  const gists = [
    { id: 'pub', public: true, updated_at: '2026-12-25T00:00:00Z', files: { [CS.GIST_FILES.meta]: { content: '{}' } } },
    { id: 'old', public: false, updated_at: '2026-12-20T00:00:00Z', files: { [CS.GIST_FILES.meta]: { content: '{}' } } },
    { id: 'new', public: false, updated_at: '2026-12-24T00:00:00Z', files: {
      [CS.GIST_FILES.meta]: { content: '{broken' },
      [CS.GIST_FILES.notebook]: { truncated: true, raw_url: 'https://raw/nb.json', content: '{}' },
    } },
  ]
  const found = CS.findSyncGist(gists)
  assert.equal(found.id, 'new')
  assert.deepEqual(CS.truncatedFiles(found), [{ name: CS.GIST_FILES.notebook, rawUrl: 'https://raw/nb.json' }])
  const parsed = CS.parseRemoteGist(found, { [CS.GIST_FILES.notebook]: '{"v":1,"devices":{},"shared":{}}' })
  assert.equal(parsed.meta, null)
  assert.equal(parsed.notebook.v, 1)
})

test('preview summarize reports local, remote, and merged counts accurately', () => {
  const win1 = CS.computeSync({ local: makeWinLocal(), remote: null, cursor: null, device: WIN, nowMs: 1000 })
  const r1 = remoteFromFiles(win1.nextRemoteFiles)
  const mac1 = CS.computeSync({ local: makeMacLocal(), remote: r1, cursor: null, device: MAC, nowMs: 2000 })
  assert.equal(mac1.preview.local.rounds, 10)
  assert.equal(mac1.preview.remote.rounds, 10)
  assert.equal(mac1.preview.merged.rounds, 20)
  assert.equal(mac1.preview.merged.cardsUnique, 3)
  assert.equal(mac1.preview.merged.dust, 650) // 200 got + 500 gift - 50 used
  assert.equal(mac1.preview.merged.friendPairs, 2)
})

test('304/missing remote, incomplete meta, missing truncated, or corrupt JSON never wipes other devices', () => {
  const devA = { id: 'dev-a', name: 'DevA', platform: 'mac' }
  const devB = { id: 'dev-b', name: 'DevB', platform: 'mac' }
  const localA = {
    notebook: { v: 1, installedAt: 100, liveSince: 100, backfilled: true, chars: { claude: { rounds: 357, minutes: 2000, pats: 143, pokes: 7 } } },
    cards: { v: 1, packs: { got: 10, used: 2 }, petPacks: {}, dust: { got: 100, used: 0 }, gift: 500, bonus: { all: 0, pets: {} }, claims: { day: null, n: 0, last: 0 }, sets: { s1: { owned: { 'c-a': 2 } } } },
    friendship: { 'claude+gpt': { points: 30, day: '2026-12-25', today: 2, lastCowork: 1000 } },
    settings: {},
  }
  const localB = {
    notebook: { v: 1, installedAt: 200, liveSince: 200, backfilled: true, chars: { claude: { rounds: 226, minutes: 1524, pats: 127, pokes: 9 } } },
    cards: { v: 1, packs: { got: 6, used: 1 }, petPacks: {}, dust: { got: 80, used: 0 }, gift: 500, bonus: { all: 0, pets: {} }, claims: { day: null, n: 0, last: 0 }, sets: { s1: { owned: { 'c-b': 1 } } } },
    friendship: { 'claude+gpt': { points: 20, day: '2026-12-25', today: 1, lastCowork: 2000 } },
    settings: {},
  }

  // A pushes 357, B merges 357 + 226 = 583
  const syncA = CS.computeSync({ local: localA, remote: null, cursor: null, device: devA, nowMs: 1000 })
  const remoteAfterA = remoteFromFiles(syncA.nextRemoteFiles)
  const syncB = CS.computeSync({ local: localB, remote: remoteAfterA, cursor: null, device: devB, nowMs: 2000 })
  assert.equal(syncB.mergedLocal.notebook.chars.claude.rounds, 583)
  const remoteAfterB = remoteFromFiles(syncB.nextRemoteFiles)

  // Local B advances +5 rounds (588) while dirty
  const dirtyB = structuredClone(syncB.mergedLocal)
  dirtyB.notebook.chars.claude.rounds += 5

  // Guard 1: expectRemote=true + remote=null (simulates 304 bug)
  const blockedExpect = CS.computeSync({ local: dirtyB, remote: null, cursor: syncB.nextCursor, device: devB, expectRemote: true, nowMs: 3000 })
  assert.equal(blockedExpect.code, 'incomplete_remote')
  assert.equal(blockedExpect.nextRemoteFiles, undefined)

  // Guard 2: even without expectRemote, non-empty cursor.baseRemote + remote=null blocks
  const blockedCursor = CS.computeSync({ local: dirtyB, remote: null, cursor: syncB.nextCursor, device: devB, expectRemote: false, nowMs: 3000 })
  assert.equal(blockedCursor.code, 'missing_remote')
  assert.equal(blockedCursor.nextRemoteFiles, undefined)

  // Guard 3: remote missing meta
  const blockedNoMeta = CS.computeSync({ local: dirtyB, remote: { ...remoteAfterB, meta: null }, cursor: syncB.nextCursor, device: devB, expectRemote: true, nowMs: 3000 })
  assert.equal(blockedNoMeta.code, 'incomplete_remote')

  // Guard 4: truncated file missing override
  const truncGist = {
    public: false,
    files: {
      [CS.GIST_FILES.meta]: { content: syncB.nextRemoteFiles[CS.GIST_FILES.meta] },
      [CS.GIST_FILES.notebook]: { truncated: true, raw_url: 'https://raw/nb.json', content: '{}' },
      [CS.GIST_FILES.cards]: { content: syncB.nextRemoteFiles[CS.GIST_FILES.cards] },
      [CS.GIST_FILES.friendship]: { content: syncB.nextRemoteFiles[CS.GIST_FILES.friendship] },
    },
  }
  const parsedTrunc = CS.parseRemoteGist(truncGist, {})
  assert.deepEqual(parsedTrunc._missingTruncated, [CS.GIST_FILES.notebook])
  const blockedTrunc = CS.computeSync({ local: dirtyB, remote: parsedTrunc, cursor: syncB.nextCursor, device: devB, expectRemote: true, nowMs: 3000 })
  assert.equal(blockedTrunc.code, 'corrupt_remote')

  // Guard 5: corrupt JSON file
  const corruptGist = {
    public: false,
    files: {
      [CS.GIST_FILES.meta]: { content: syncB.nextRemoteFiles[CS.GIST_FILES.meta] },
      [CS.GIST_FILES.notebook]: { content: '{broken-json' },
      [CS.GIST_FILES.cards]: { content: syncB.nextRemoteFiles[CS.GIST_FILES.cards] },
      [CS.GIST_FILES.friendship]: { content: syncB.nextRemoteFiles[CS.GIST_FILES.friendship] },
    },
  }
  const parsedCorrupt = CS.parseRemoteGist(corruptGist)
  assert.deepEqual(parsedCorrupt._corruptFiles, [CS.GIST_FILES.notebook])
  const blockedCorrupt = CS.computeSync({ local: dirtyB, remote: parsedCorrupt, cursor: syncB.nextCursor, device: devB, expectRemote: true, nowMs: 3000 })
  assert.equal(blockedCorrupt.code, 'corrupt_remote')

  // Guard 6: with full remote, dirty B merges cleanly to 588 and preserves A's 357
  const okSync = CS.computeSync({ local: dirtyB, remote: remoteAfterB, cursor: syncB.nextCursor, device: devB, expectRemote: true, nowMs: 3000 })
  assert.equal(okSync.error, undefined)
  assert.equal(okSync.mergedLocal.notebook.chars.claude.rounds, 588)
  const nextNb = JSON.parse(okSync.nextRemoteFiles[CS.GIST_FILES.notebook])
  assert.equal(nextNb.devices['dev-a'].chars.claude.rounds, 357)
  assert.equal(nextNb.devices['dev-b'].chars.claude.rounds, 231)
})

test('disconnect and reconnect with same deviceId does not double other devices progress', () => {
  const s1 = CS.computeSync({ local: makeWinLocal(), remote: null, cursor: null, device: WIN, nowMs: 1000 })
  let remote = remoteFromFiles(s1.nextRemoteFiles)
  const s2 = CS.computeSync({ local: makeMacLocal(), remote, cursor: null, device: MAC, nowMs: 2000 })
  remote = remoteFromFiles(s2.nextRemoteFiles)

  // Mac disconnects (cursor cleared, deviceId preserved) and plays offline (+4 rounds, +1 pack, +5 points)
  const offlineMac = structuredClone(s2.mergedLocal)
  offlineMac.notebook.chars.gpt.rounds += 4
  offlineMac.cards.packs.got += 1
  offlineMac.friendship['claude+gpt'].points += 5

  // Reconnect to same Gist with cursor = null
  const reconn = CS.computeSync({ local: offlineMac, remote, cursor: null, device: MAC, expectRemote: true, nowMs: 3000 })
  assert.equal(reconn.error, undefined)
  assert.equal(reconn.mergedLocal.notebook.chars.gpt.rounds, 17 + 4)
  assert.equal(reconn.mergedLocal.cards.packs.got, 9 + 1)
  assert.equal(reconn.mergedLocal.friendship['claude+gpt'].points, 65 + 5)
})
