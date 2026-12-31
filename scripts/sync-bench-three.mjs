// Three devices for `sync-bench.mjs`: a laptop and a phone that are both paired with a PC and
// get linked through it. Each two have a cable of their own, so it shows what goes directly.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const ARRIVED = 'SELECT EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1)';
/** The dictations and their words, and the total that Home shows. It comes from a counter of each device. */
const COUNTS = `SELECT COUNT(*)||' dictations, '||COUNT(DISTINCT uuid)||' different, '||SUM(words)||' words, '||
  (COALESCE((SELECT total_words FROM lifetime_stats WHERE id=1),0)+COALESCE((SELECT SUM(total_words) FROM combined_device_counters),0))||' in total' FROM transcriptions`;

/** Adds the third device and its two cables. Only addresses like Tailscale's, and no discovery. */
async function join(lab, { Device, ADDRESSES, args, sleep, sh }, sizes, binaries) {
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
  const counts = () => Promise.all(lab.pair.map((device) => device.query(COUNTS)));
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
