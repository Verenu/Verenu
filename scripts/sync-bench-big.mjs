// Syncs that are much bigger than normal, for `sync-bench.mjs`: what the Sync page shows of them on
// both devices, through a dropped connection, a restart and another route.
import path from 'node:path';

const HOME = ['192.168.50.1', '192.168.50.2'];

/** Reads what the pages show, again and again, and checks it when asked. */
function watch(devices, sleep) {
  const seen = devices.map(() => []);
  let on = true;
  const loop = (async () => {
    while (on) {
      await Promise.all(devices.map(async (device, index) => {
        if (device.exited) return;
        const peers = (await device.send('status').catch(() => null))?.peers ?? [];
        const told = await device.query('SELECT group_concat(catch_up_told) FROM sync_peers').catch(() => null);
        const knows = peers.some((peer) => 'catch_up' in peer);
        seen[index].push({ at: Date.now(), knows, told, peers: Object.fromEntries(peers.map((peer) => [peer.uuid[0], { state: peer.state, route: peer.route, ...peer.catch_up }])) });
      }));
      await sleep(100);
    }
  })();
  return async () => {
    on = false;
    await loop;
    return seen.map((samples) => {
      const peers = [...new Set(samples.flatMap((sample) => Object.keys(sample.peers)))];
      return Object.fromEntries(peers.map((peer) => {
        const shown = samples.map((sample) => sample.peers[peer]).filter((view) => view?.records !== undefined);
        const percents = shown.filter((view) => !view.done && view.percent !== null).map((view) => view.percent);
        const firsts = samples.findIndex((sample) => sample.peers[peer]?.records !== undefined);
        return [peer, {
          knows: samples.some((sample) => sample.knows), shown: shown.length > 0, unknown: shown.filter((view) => view.percent === null).length, from: percents[0], to: percents.at(-1), values: new Set(percents).size,
          backwards: percents.filter((percent, index) => percent < percents[index - 1]).length, done: shown.some((view) => view.done), most: Math.max(0, ...shown.map((view) => view.records)),
          // Moments without a bar between the first and the last one with it.
          gaps: firsts < 0 ? 0 : samples.slice(firsts, samples.findLastIndex((sample) => sample.peers[peer]?.records !== undefined)).filter((sample) => sample.peers[peer]?.records === undefined).length,
          routes: [...new Set(shown.map((view) => view.route))],
        }];
      }));
    });
  };
}

const RECORDS = '(SELECT COUNT(*) FROM transcriptions)+(SELECT COUNT(*) FROM api_calls)';
const DICTATIONS = 'SELECT COUNT(*) FROM transcriptions';

export async function big(lab, { ADDRESSES, args, history, sleep, sh, LINKS }) {
  const older = !!args.other;
  const record = (step, ok, more = {}) => lab.record({ scenario: 'big', step, missed: ok ? 0 : 1, ...more });
  lab.shape(LINKS[lab.link].netem);
  await lab.devices(Number(args.seed ?? 1), { history });
  const [a, b] = lab.pair;
  let all = await a.query(`SELECT ${RECORDS}`);
  const until = async (share) => { while (await b.query(`SELECT ${RECORDS}`) < all * share) await sleep(50); };
  /** One bar that only grows, says that it is done, and stays while anything is left. */
  const fine = ({ knows, shown, backwards, done, unknown }, gaps) => older && !knows || shown && !backwards && done && (older || !unknown) && (gaps ?? 0) === 0;

  let stop = watch(lab.pair, sleep);
  await lab.connect();
  if (args.break === 'cut') { await until(0.3); lab.cut(); await sleep(8000); lab.restore(); }
  if (args.break === 'restart') { await until(0.4); await b.crash(); await b.again(); }
  if (args.break === 'route') {
    // The first sync stays on the connection that paired the two. After that they move freely.
    await lab.converge(60_000);
    await sleep(5000);
    sh(`ip link add eth0 type veth peer name eth0 netns ${lab.peer.pid}`);
    [0, 1].forEach((index) => lab.inside(index, `nft add rule inet bench out oifname eth0 counter name sent
      nft 'add chain inet bench home { type filter hook input priority 0; udp dport 5353 drop; }'
      tc qdisc replace dev eth0 root netem delay 1ms rate 150kbit limit 200; ip addr add ${HOME[index]}/24 dev eth0; ip link set eth0 up`));
    const takes = async (route) => { while ((await b.send('status')).peers[0]?.route !== route) await sleep(100); console.error(`route ${route}`); };
    await takes('lan');
    await stop();
    await b.stop();
    await a.send('dictate', { count: 2500 });
    all = await a.query(`SELECT ${RECORDS}`);
    stop = watch(lab.pair, sleep);
    await b.again();
    await until(0.4);
    console.error('40 percent');
    await takes('lan');
    lab.inside(1, 'ip addr flush dev eth0');
    await takes('tailscale');
    record('on another route before the end', await b.query(`SELECT ${RECORDS}`) < all);
  }
  const equal = await lab.converge(300_000);
  await sleep(3000);
  let seen = (await stop()).map((peers) => Object.values(peers)[0]);
  // A restarted app has nothing to show until it is linked again.
  record(`first sync${args.break ? `, ${args.break}` : ''}`, equal && seen.every((views) => fine(views, args.break ? 0 : views.gaps)), { records: all, seen });
  if (args.break || args.first) return;

  const away = async (step, dictations, wanted) => {
    // The last "All caught up" leaves first.
    await sleep(6500);
    await b.stop();
    await a.send('dictate', { count: dictations });
    stop = watch([a], sleep);
    const back = Date.now();
    await b.again();
    const more = watch([b], sleep);
    const same = await lab.converge(200_000);
    const ms = Date.now() - back;
    await sleep(2500);
    seen = [...await stop(), ...await more()].map((peers) => Object.values(peers)[0]);
    record(step, same && seen.every((views) => wanted ? fine(views) : !views?.shown), { ms, seen, dictations: await b.query(DICTATIONS) });
  };
  await away('offline for 2,500 dictations', 2500, true);
  await away('offline for 60 dictations', 60, false);

  await a.send('remove', { uuid: b.uuid });
  await sleep(2000);
  stop = watch(lab.pair, sleep);
  await lab.connect();
  const same = await lab.converge(200_000);
  await sleep(3000);
  seen = (await stop()).map((peers) => Object.values(peers)[0]);
  record('paired again, both have everything', same && seen.every((views) => !views?.shown), { seen });
}

/** A phone that was away gets the same from a laptop and a PC at once. */
export async function bigthree(lab, kit, join) {
  const { sleep } = kit;
  const [laptop, pc, phone] = await join(lab, kit, 400, [0, 1, 2].map(() => lab.binaries[0]));
  await laptop.send('link', { uuid: phone.uuid });
  await sleep(2500);
  await phone.send('link', { uuid: laptop.uuid });
  await sleep(6000);
  await phone.stop();
  await pc.send('dictate', { count: 1500 });
  if (!await two(lab, sleep)) throw new Error('the first two did not get the same data');
  const stop = watch([laptop, pc], sleep);
  await phone.again();
  const more = watch([phone], sleep);
  const equal = await lab.converge(240_000);
  await sleep(4000);
  const seen = [...await stop(), ...await more()];
  const own = seen[2];
  const shown = Object.values(own).filter((views) => views.shown);
  lab.record({ scenario: 'bigthree', step: 'the phone catches up with both', equal, missed: equal && shown.length >= 1 && shown.every((views) => !views.backwards && views.done && !views.unknown) ? 0 : 1, seen,
    told: await phone.query('SELECT group_concat(name||catch_up_told) FROM sync_peers'), directory: path.basename(lab.root) });
}

async function two(lab, sleep) {
  const [laptop, pc] = lab.pair;
  for (let attempt = 0; attempt < 600; attempt++) { if (await laptop.query(DICTATIONS) === await pc.query(DICTATIONS)) return true; await sleep(100); }
  return false;
}
