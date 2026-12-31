// Three devices for `sync-bench.mjs`: a laptop and a phone that are both paired with a PC and
// get linked through it. Each two have a cable of their own, so it shows what goes directly.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';

const ARRIVED = 'SELECT EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1)';
/** The total that Home shows. A build from before `all_time_counts` adds up the counter of each device. */
const TOTALS = ['SELECT total_words FROM all_time_counts',
  'SELECT COALESCE((SELECT total_words FROM lifetime_stats WHERE id=1),0)+COALESCE((SELECT SUM(total_words) FROM combined_device_counters),0)'];
const COUNTS = `SELECT COUNT(*)||' dictations, '||COUNT(DISTINCT uuid)||' different, '||SUM(words)||' words, ' FROM transcriptions`;
const total = async (device) => await device.query(TOTALS[0]) ?? await device.query(TOTALS[1]);

/** Adds the third device and its two cables. Only addresses like Tailscale's, and no discovery. */
export async function join(lab, { Device, ADDRESSES, args, sleep, sh }, sizes, binaries) {
  const seed = Number(args.seed ?? 1);
  if (!lab.third) {
    lab.third = spawn('unshare', ['-n', 'sleep', 'infinity'], { stdio: 'ignore' });
    const own = fs.readlinkSync('/proc/self/ns/net');
    while (fs.readlinkSync(`/proc/${lab.third.pid}/ns/net`) === own) await sleep(10);
    lab.enter.push(['nsenter', '-t', String(lab.third.pid), '-n']);
    sh(`ip link add direct type veth peer name direct netns ${lab.third.pid}`);
    lab.inside(1, `ip link add other type veth peer name other netns ${lab.third.pid}`);
    lab.inside(2, `ip link set lo up; sysctl -qw net.ipv4.tcp_congestion_control=cubic net.ipv6.conf.all.disable_ipv6=1
      nft add table inet bench; nft 'add chain inet bench out { type filter hook output priority 0; }'`);
    for (const [index, cable, to] of [[0, 'direct', 2], [2, 'direct', 0], [1, 'other', 2], [2, 'other', 1]]) {
      lab.inside(index, `ip addr add ${ADDRESSES[index]}/32 dev ${cable}; ip link set ${cable} mtu 1280 gso_max_segs 1 gso_max_size 1280 up
        ip route add ${ADDRESSES[to]}/32 dev ${cable} src ${ADDRESSES[index]}; tc qdisc replace dev ${cable} root netem delay 20ms
        nft add counter inet bench ${cable}; nft add rule inet bench out oifname ${cable} counter name ${cable}`);
    }
    for (const index of [0, 1, 2]) lab.inside(index, "nft 'add chain inet bench quiet { type filter hook input priority 0; udp dport 5353 drop; ip daddr 224.0.0.0/4 drop; }'");
  }
  lab.shape('delay 20ms');
  lab.root = fs.mkdtempSync(path.join(process.env.TMPDIR ?? '/tmp', 'verenu-sync-bench-'));
  lab.pair = [0, 1, 2].map((index) => new Device(index, lab.enter[index]));
  // One after the other: the toolkit does not always start three times at once.
  for (const [index, device] of lab.pair.entries()) await device.start(binaries[index], lab.text, path.join(lab.root, String(index)), seed);
  const [laptop, pc, phone] = lab.pair;
  await pc.send('seed', { contexts: 8, terms: 300, dictations: sizes });
  for (const device of [laptop, phone]) await pair(device, pc, ADDRESSES[1]);
  if (!await lab.converge(240_000)) throw new Error('the three devices did not get the same data');
  await sleep(5000);
  return [laptop, pc, phone];
}

async function pair(from, to, address) {
  await to.page(true);
  const { code, error } = await from.send('pair', { details: `verenu-sync://${to.uuid}@${address}:${to.port}` });
  const accepted = error ? { error } : await to.send('accept', { code });
  await to.page(false);
  if (accepted.error) throw new Error(accepted.error);
}

function tools(lab, { sleep }, scenario) {
  const record = (step, ok, more = {}) => lab.record({ scenario, step, missed: ok ? 0 : 1, ...more });
  const until = async (wanted, limit = 30_000) => {
    const started = Date.now();
    do { if (await wanted()) return Date.now() - started; await sleep(50); } while (Date.now() - started < limit);
    return null;
  };
  const about = async (device, other) => (await device.send('status')).introductions.find((found) => found.uuid === other.uuid);
  const state = async (device, other) => (await about(device, other))?.state;
  const peer = async (device, other) => (await device.send('status')).peers.find((found) => found.uuid === other.uuid);
  const becomes = (device, other, wanted, limit) => until(async () => await state(device, other) === wanted, limit);
  /** Paired, and each has seen the other's key on a direct connection. */
  const linked = (one, two, limit) => until(async () => {
    const found = await Promise.all([peer(one, two), peer(two, one)]);
    return found.every((device) => device && !device.introduced_by && device.state === 'synced');
  }, limit);
  /** Bytes on all three cables, and those on the direct one. */
  const bytes = () => {
    const [laptop, pc, phone] = lab.pair;
    const direct = laptop.sent('direct').bytes + phone.sent('direct').bytes;
    return { all: laptop.sent().bytes + pc.sent().bytes + pc.sent('other').bytes + phone.sent('other').bytes + direct, direct };
  };
  const since = (before) => { const now = bytes(); return { all: now.all - before.all, direct: now.direct - before.direct }; };
  const silence = async (quiet = 4000, limit = 60_000) => {
    let last = bytes().all;
    let since = Date.now();
    const started = since;
    while (Date.now() - since < quiet && Date.now() - started < limit) { await sleep(100); const now = bytes().all; if (now !== last) { last = now; since = Date.now(); } }
  };
  /** The dictations and their words, and the total. */
  const counts = () => Promise.all(lab.pair.map(async (device) => `${await device.query(COUNTS)}${await total(device)} in total`));
  const arrives = async (from, to) => {
    const { at, uuid } = await from.send('dictate');
    const seen = await Promise.all(to.map((device) => device.send('wait', { sql: ARRIVED, value: uuid, timeout_ms: 30_000 })));
    return seen.map((seen) => seen.at ? Math.round((seen.at - at) / 1000) : null);
  };
  const unlink = async (one, two) => {
    await one.send('remove', { uuid: two.uuid });
    return until(async () => !await peer(two, one));
  };
  const same = async (values) => new Set(await values).size === 1;
  return { record, until, about, state, peer, becomes, linked, bytes, since, silence, counts, arrives, unlink, same };
}

/** The whole way with a big history on all three. */
export async function through(lab, kit) {
  const [laptop, pc, phone] = await join(lab, kit, kit.history, [0, 1, 2].map(() => lab.binaries[0]));
  const { record, about, becomes, linked, bytes, since, silence, counts, arrives, peer, unlink, same } = tools(lab, kit, 'through');
  await silence();
  const [there, here] = [await about(laptop, phone), await about(phone, laptop)];
  record('each is offered the other, and nothing more', [there, here].every((found) => found?.state === 'known' && found.via) && !await peer(laptop, phone) && !await peer(phone, laptop));

  const before = await counts();
  const memory = await lab.usage('measure');
  let start = bytes();
  await laptop.send('link', { uuid: phone.uuid });
  const asked = await becomes(phone, laptop, 'asks');
  await silence();
  record('asked', asked !== null && !await peer(laptop, phone) && !await peer(phone, laptop), { ms: asked, bytes: since(start) });

  start = bytes();
  await phone.send('link', { uuid: laptop.uuid });
  const done = await linked(laptop, phone);
  const peak = await lab.usage('usage');
  await silence();
  record('linked and up to date', done !== null && await lab.converge(1000), { ms: done, bytes: since(start), memory_kb: memory.map((now) => now.memory_kb), peak_kb: peak.map((now) => now.peak_kb), cpu_ms: peak.map((now, index) => now.cpu_ms - memory[index].cpu_ms) });
  const after = await counts();
  record('counts are as before', await same([...before, ...after]), { before: before[0], after });

  for (const [name, from] of [['laptop', laptop], ['pc', pc], ['phone', phone]]) {
    await silence();
    start = bytes();
    const ms = await arrives(from, lab.pair.filter((device) => device !== from));
    await silence();
    record(`one dictation on the ${name}`, !ms.includes(null) && await lab.converge(5000) && await same(counts()), { ms, bytes: since(start) });
  }
  start = bytes();
  await kit.sleep(60_000);
  record('an idle minute', true, { bytes: since(start) });

  await pc.stop();
  record('the pc is off', !(await arrives(laptop, [phone])).includes(null) && !(await arrives(phone, [laptop])).includes(null));
  await pc.again();
  record('the pc is back', await lab.converge(30_000) && await same(counts()));

  await unlink(laptop, pc);
  const ms = [...await arrives(laptop, [phone]), ...await arrives(phone, [laptop])];
  record('the pc is removed from the laptop', !ms.includes(null) && !!await peer(laptop, phone), { ms });
  record('end', await lab.converge(30_000) && await same(counts()), { counts: (await counts())[0] });
}

/** What can happen on the way. */
export async function introduce(lab, kit) {
  const [laptop, pc, phone] = await join(lab, kit, 300, [0, 1, 2].map(() => lab.binaries[0]));
  const { record, about, state, peer, until, becomes, linked, bytes, since, silence, arrives, unlink } = tools(lab, kit, 'introduce');
  const offered = () => until(async () => (await state(laptop, phone)) === 'known' && (await state(phone, laptop)) === 'known');
  const uuid = (device) => ({ uuid: device.uuid });
  const separate = async (step) => {
    const heard = await unlink(laptop, phone);
    const back = await offered();
    const found = await Promise.all([about(laptop, phone), about(phone, laptop)]);
    record(step, heard !== null && back !== null && found.every((device) => device.quiet), { quiet: found.map((device) => device?.quiet) });
  };

  await offered();
  await Promise.all([laptop.send('link', uuid(phone)), phone.send('link', uuid(laptop))]);
  let ms = await linked(laptop, phone);
  record('both tap at once', ms !== null, { ms });
  const twice = await laptop.send('link', uuid(phone));
  record('already paired', !!twice.error && !await about(laptop, phone) && !await about(phone, laptop), { error: twice.error });
  await separate('removed, and not suggested again');

  await laptop.send('link', uuid(phone));
  await becomes(phone, laptop, 'asks');
  await phone.send('decline', uuid(laptop));
  ms = await becomes(laptop, phone, 'declined');
  record('the phone says no', ms !== null && !await peer(laptop, phone) && !await peer(phone, laptop) && (await about(phone, laptop))?.quiet === true, { ms });

  // Nobody is there at the same time as the others.
  await phone.stop();
  await pc.stop();
  await laptop.send('link', uuid(phone));
  await pc.again();
  await until(async () => await pc.query('SELECT COUNT(*) FROM sync_requests') === 1);
  await laptop.stop();
  await phone.again();
  const asked = await becomes(phone, laptop, 'asks');
  await pc.stop();
  await phone.send('link', uuid(laptop));
  await phone.stop();
  await phone.again();
  const waits = await state(phone, laptop);
  await pc.again();
  await until(async () => !!await peer(phone, laptop));
  await phone.stop();
  await laptop.again();
  await until(async () => !!await peer(laptop, phone));
  await pc.stop();
  await phone.again();
  ms = await linked(laptop, phone, 45_000);
  record('never all three at once, with restarts between the taps', asked !== null && waits === 'answered' && ms !== null && !(await arrives(laptop, [phone])).includes(null), { asked, waits, ms });
  await pc.again();
  await lab.converge(30_000);
  await separate('removed again');

  // The pc knows both, and the two cannot reach each other.
  const direct = (loss) => [0, 2].forEach((index) => lab.inside(index, `tc qdisc replace dev direct root netem ${loss}`));
  direct('loss 100%');
  await laptop.send('link', uuid(phone));
  await becomes(phone, laptop, 'asks');
  await phone.send('link', uuid(laptop));
  const told = await until(async () => (await Promise.all([peer(laptop, phone), peer(phone, laptop)])).every((device) => device?.introduced_by && device.state === 'offline' && device.reason), 45_000);
  const seen = await Promise.all([peer(laptop, phone), peer(phone, laptop)]);
  record('no direct way, and both say so', told !== null, { ms: told, seen: seen.map((device) => device && { state: device.state, reason: device.reason, by: !!device.introduced_by }) });
  let start = bytes();
  await kit.sleep(60_000);
  record('a minute of trying', true, { bytes: since(start) });
  record('the pc still passes changes on', !(await arrives(laptop, [phone])).includes(null));
  direct('delay 20ms');
  ms = await linked(laptop, phone, 90_000);
  record('a direct way again', ms !== null, { ms });
  await separate('removed once more');

  await laptop.send('link', uuid(phone));
  await becomes(phone, laptop, 'asks');
  await unlink(laptop, pc);
  const dead = await until(async () => await state(phone, laptop) !== 'asks');
  await phone.send('link', uuid(laptop));
  await kit.sleep(5000);
  record('the pair with the pc is removed before the second tap', dead !== null && !await peer(laptop, phone) && !await peer(phone, laptop), { ms: dead });
  await silence();
  record('end', true);
}

/** One of the three has an older build. The others are not offered what cannot work. */
export async function mixed(lab, kit) {
  const old = Number(kit.args.old ?? 1);
  const devices = await join(lab, kit, 60, [0, 1, 2].map((index) => lab.binaries[index === old ? 1 : 0]));
  const { record, arrives } = tools(lab, kit, 'mixed');
  const [laptop, , phone] = devices;
  for (const [from, other] of [[laptop, phone], [phone, laptop]]) {
    if (from.index === old) continue;
    const { introductions } = await from.send('status');
    const answer = await from.send('link', { uuid: other.uuid });
    record(`device ${old} is older, seen from device ${from.index}`, introductions.length === 0 && !!answer.error, { error: answer.error });
  }
  const ms = [];
  for (const from of devices) ms.push(...await arrives(from, devices.filter((device) => device !== from)));
  record(`device ${old} is older, and everything still syncs`, !ms.includes(null) && await lab.converge(20_000), { ms });
}

/** The total on Home: a number that was too high, deletes, cleaned up history, a backup, and an
    older build. Starts with `--other`, an older build, on all three when there is one. */
export async function words(lab, kit) {
  const old = lab.binaries[1] === lab.binaries[0] ? null : lab.binaries[1];
  const devices = await join(lab, kit, Math.min(kit.history, 300), [0, 1, 2].map(() => old ?? lab.binaries[0]));
  const { record: write, until, bytes, since, silence, arrives } = tools(lab, kit, 'words');
  const [laptop, pc, phone] = devices;
  const others = (device) => devices.filter((other) => other !== device);
  const totals = () => Promise.all(devices.map(total));
  const all = (wanted, limit = 60_000) => until(async () => (await totals()).every((found) => found === wanted), limit);
  /** Whether the day's words are those of the day's dictations, on each device. */
  const today = () => Promise.all(devices.map((device) => device.query(`SELECT COALESCE((SELECT total_words FROM transcription_daily_stats WHERE day=date('now','localtime')),0)
    - (SELECT COALESCE(SUM(words),0) FROM transcriptions WHERE date(created_at,'localtime')=date('now','localtime'))`)));
  const check = async (step, wanted, more = {}) => { const ms = await all(wanted); await record(step, ms !== null, { ms, wanted, totals: await totals(), ...more }); };
  // Seeding leaves one backdated dictation in today's words, on every build.
  const seeded = await today();
  const record = async (step, ok, more = {}) => {
    const right = (await today()).every((words, index) => words === seeded[index]);
    write(step, ok && right, right ? more : { ...more, today: 'does not match the history' });
  };
  const line = (up) => {
    if (up) lab.shape('delay 20ms'); else lab.cut();
    for (const [index, cable] of [[0, 'direct'], [2, 'direct'], [1, 'other'], [2, 'other']]) lab.inside(index, `tc qdisc replace dev ${cable} root netem ${up ? 'delay 20ms' : 'loss 100%'}`);
  };
  const update = async (device) => { await device.stop(); device.starting[0] = lab.binaries[0]; await device.again(); };
  /** What some dictations add to the total. */
  const added = async (device, uuids) => await device.query(`SELECT SUM(COALESCE(spoken_words, words)) FROM transcriptions WHERE uuid IN (${uuids.map((uuid) => `'${uuid}'`).join()})`);
  const dictate = async (device, count) => { const uuids = []; for (let index = 0; index < count; index++) uuids.push((await device.send('dictate')).uuid); return uuids; };
  const here = async (uuids, limit = 60_000) => until(async () => (await Promise.all(devices.map((device) => device.query(`SELECT COUNT(*) FROM transcriptions WHERE uuid IN (${uuids.map((uuid) => `'${uuid}'`).join()})`)))).every((count) => count === uuids.length), limit);
  const remove = (device, uuids) => uuids.reduce((before, uuid) => before.then(() => device.send('delete', { uuid })), Promise.resolve());
  /** The bytes of one dictation and of deleting it, on all three cables. */
  const cost = async (name) => {
    const spent = { dictation: [], delete: [] };
    for (const from of [...devices, ...devices]) {
      await silence(1500);
      let start = bytes();
      const [uuid] = await dictate(from, 1);
      await here([uuid]);
      await silence(1500);
      spent.dictation.push(since(start).all);
      start = bytes();
      await remove(from, [uuid]);
      await until(async () => (await Promise.all(devices.map((device) => device.query(`SELECT COUNT(*) FROM transcriptions WHERE uuid='${uuid}'`)))).every((count) => count === 0));
      await silence(1500);
      spent.delete.push(since(start).all);
    }
    await record(`bytes, ${name}`, true, spent);
  };

  // A dictation was counted with too many words. The others have that number when the app repairs it.
  await here(await dictate(laptop, 2));
  await here(await dictate(phone, 2));
  const right = await total(pc);
  if (old) {
    await cost('older builds');
    const now = await total(pc);
    const db = new DatabaseSync(path.join(pc.directory, 'data/verenu.db'), { timeout: 5000 });
    db.exec(`BEGIN IMMEDIATE; UPDATE transcriptions SET words=words+20 WHERE id IN (SELECT id FROM transcriptions WHERE spoken_words IS NOT NULL ORDER BY id LIMIT 30);
      UPDATE lifetime_stats SET total_words=total_words+600; COMMIT;`);
    db.close();
    await arrives(pc, [laptop, phone]);
    const extra = await total(pc) - 600 - now;
    await all(now + extra + 600);
    await pc.stop();
    await pc.again();
    await arrives(phone, [laptop, pc]);
    await silence();
    const wrong = await totals();
    const newest = await pc.query('SELECT MAX(id) FROM transcriptions');
    await record('older builds: the pc repairs its number and the others keep the old one', wrong[0] === wrong[2] && wrong[0] - wrong[1] === 600, { totals: wrong });
    // One at a time, as it goes in a home. `--old` stays behind the longest.
    const last = devices[Number(kit.args.old ?? 0)];
    const names = new Map([[laptop, 'laptop'], [pc, 'pc'], [phone, 'phone']]);
    const early = [pc, phone, laptop].filter((device) => device !== last);
    for (const device of early) {
      await update(device);
      await arrives(device, others(device));
      await silence();
      await record(`the ${names.get(device)} is updated`, true, { totals: await totals() });
    }
    const mine = await dictate(last, 2);
    await here(mine);
    const before = await Promise.all(early.map(total));
    const less = await added(pc, mine);
    await remove(last, [mine[0]]);
    await remove(early[1], [mine[1]]);
    const fell = async () => (await Promise.all(early.map(total))).every((found, index) => found === before[index] - less);
    await until(fell);
    await silence();
    await record(`a delete on the older ${names.get(last)}, and one of its dictations on an updated device`, await fell(), { before, less, totals: await totals() });
    await update(last);
    await check('all are updated, and nobody pressed anything', wrong[1] + await pc.query(`SELECT SUM(words) FROM transcriptions WHERE id>${newest}`));
  } else {
    await check('the same total', right);
  }

  await cost('this build');
  let now = await total(pc);
  const made = [];
  for (const device of devices) made.push(await dictate(device, 4));
  await here(made.flat());
  now += await added(pc, made.flat());
  await check('new dictations', now);
  const backup = JSON.parse(fs.readFileSync((await laptop.send('export')).path, 'utf8'));

  line(false);
  await kit.sleep(1000);
  // Each deletes one of its own and one from another device, and all delete the same one.
  const gone = [[made[0][0], made[1][0], made[2][3]], [made[1][1], made[2][0], made[2][3]], [made[2][1], made[0][1], made[2][3]]];
  const own = [];
  for (const [index, device] of devices.entries()) {
    const words = await added(device, gone[index]);
    await remove(device, gone[index]);
    own.push(await total(device) === now - words);
  }
  await record('deleted offline, and each shows it at once', own.every(Boolean), { totals: await totals() });
  now -= await words_of(backup, gone.flat());
  line(true);
  await until(async () => new Set(await totals()).size > 1 && (await totals()).some((found) => found === now), 20_000);
  await phone.crash();
  await phone.again();
  await check('together again, with a crash of the phone halfway', now);

  const kept = await phone.query('SELECT COUNT(*) FROM transcriptions');
  await phone.send('set', { key: 'history_retention', value: '7 days' });
  await phone.send('retain', { days: 7 });
  const left = await phone.query('SELECT COUNT(*) FROM transcriptions');
  const next = await dictate(phone, 1);
  await until(async () => (await Promise.all([laptop, pc].map((device) => device.query(`SELECT COUNT(*) FROM transcriptions WHERE uuid='${next[0]}'`)))).every((count) => count === 1));
  await silence();
  now += await added(pc, next);
  await check('the phone cleans up its history', now, { phone: [kept, left], others: await Promise.all([laptop, pc].map((device) => device.query('SELECT COUNT(*) FROM transcriptions'))) });
  // A dictation whose text only the other two still have.
  const [aged] = await Promise.all([pc.query("SELECT uuid FROM transcriptions WHERE created_at < datetime('now','-12 days') ORDER BY id LIMIT 1")]);
  now -= await added(pc, [aged]);
  await remove(pc, [aged]);
  await check('one of those is deleted on the pc', now);

  // The backup of an earlier version, with the number that was too high.
  const again = structuredClone(backup);
  const numbers = JSON.stringify(again);
  const older = JSON.parse(numbers, (key, value) => key === 'epoch' || key === 'deleted_words' ? undefined : value);
  for (const counter of older.activity.remote_counters ?? []) counter.total_words += 600;
  const imported = await laptop.send('import', { json: JSON.stringify(older) });
  now += await words_of(backup, [...new Set(gone.flat())]) + await words_of(backup, [aged]);
  await check('an old backup on the laptop brings back what was deleted since, and nothing else', now, { error: imported.error, inserted: imported.history_inserted, existing: imported.history_existing });
  await laptop.send('import', { json: JSON.stringify(older) });
  for (const device of devices) { await device.stop(); await device.again(); }
  await arrives(pc, [laptop, phone]);
  now = await total(pc);
  await check('the same backup again, and a restart of all three', now);
}

/** The words of dictations in a backup, each counted once. */
function words_of(backup, uuids) {
  const rows = new Map(backup.history.transcriptions.map((row) => [row.uuid, row.spoken_words ?? row.words]));
  return [...new Set(uuids)].reduce((sum, uuid) => sum + rows.get(uuid), 0);
}
