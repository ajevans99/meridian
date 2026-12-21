import { BookingStore, WorldTransport, describe } from "./booking.js";
import type { Boundary, Transport } from "./booking.js";
import { IndexedJournal } from "./journal.js";
import { decodeRequest } from "./contract.js";
import type { Intent, Request, Reply, Screen } from "./contract.js";

function assert(value: unknown, message: string): asserts value {
  if (!value) throw new Error(message);
}

const cuts: readonly Boundary[] = [
  "beforePersist", "afterPersist", "beforeDispatch", "afterDispatch", "beforeResponse",
  "afterResponse", "beforeApply", "afterApply", "beforeReplyPersist", "afterReplyPersist",
];

function remove(name: string): Promise<void> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.deleteDatabase(name);
    request.onsuccess = () => resolve();
    request.onerror = () => reject(request.error);
  });
}

// Execute in an actual browser after initializing both wasm-bindgen packages.
export async function runTests() {
  const name = "meridian-test-" + crypto.randomUUID();
  const local = new IndexedJournal(name);
  const authority = new IndexedJournal(name + "-world");
  const world = new WorldTransport(authority);
  const reset = async () => {
    await local.clear();
    await authority.clear();
  };
  try {
    const request = (id: unknown) => decodeRequest(JSON.stringify({ version: 1, operation: "query", id }));
    const max = "18446744073709551615";
    assert(request(max).id === max, "lossy uint64");
    for (const bad of [9007199254740992, "01", "0", "-1", "18446744073709551616"]) {
      let rejected = false;
      try { request(bad); } catch { rejected = true; }
      assert(rejected, "invalid identity accepted");
    }
    const trace: Screen[] = [];
    const store = new BookingStore(local, world, { screen: s => trace.push(s) });
    await store.send("select");
    const lost = await store.send("buy", true);
    assert(lost.stage === "unknown", "lost reply looked conclusive");
    const restarted = new BookingStore(local, world, { screen: s => trace.push(s) });
    const confirmed = await restarted.send("resume");
    assert(confirmed.stage === "confirmed", "resume failed to reconcile");
    const baseline = await authority.read();
    assert(trace.map(s => s.stage).join() === "selected,pending,unknown,pending,confirmed", "trace order");
    assert(trace[1]?.effect?.operation === "purchase", "missing durable intent");
    assert(trace[3]?.effect?.operation === "query", "blind retry");
    assert(trace[1].effect.id === trace[3].effect.id, "reconciliation changed intent ID");

    for (const cut of cuts) {
      await reset();
      const crash = new Error(cut);
      const requests: Request[] = [];
      const inFlight: Promise<Reply>[] = [];
      const transport: Transport = {
        send(request) {
          requests.push(request);
          const pending = world.send(request);
          inFlight.push(pending);
          return pending;
        },
      };
      await new BookingStore(local, transport).send("select");
      const interrupted = new BookingStore(local, transport, {
        boundary(point) {
          if (point === cut) throw crash;
        },
      });
      try {
        await interrupted.send("buy");
        throw new Error("Missing crash at " + cut);
      } catch (error) {
        if (error !== crash) throw error;
      }
      // A dispatched order may finish at World after the client exits.
      await Promise.all(inFlight);
      const recovery = new BookingStore(local, transport);
      let result = await recovery.send("resume");
      if (cut === "beforePersist") {
        assert(result.stage === "selected" && requests.length === 0, "uncommitted purchase leaked");
        result = await recovery.send("buy"); // explicit new user gesture
      }
      assert(result.stage === "confirmed", cut + " did not converge");
      assert(await authority.read() === baseline, cut + " changed the order");
      assert(requests.filter(r => r.operation === "purchase").length === 1, cut + " duplicate dispatch");
      assert(new Set(requests.map(r => r.id)).size === 1, cut + " lost the original key");
    }

    await local.clear();
    const recovery = new BookingStore(local, world);
    assert((await recovery.send("localLoss")).stage === "reauthenticate", "local-loss guard");
    assert((await recovery.send("signIn")).stage === "confirmed", "order not recovered");
    assert(await authority.read() === baseline, "sign-in changed order");

    await reset();
    await recovery.send("select");
    await recovery.send("background");
    await authority.write("remote");
    const afterAway = new BookingStore(local, world);
    const draft = await afterAway.send("resume");
    assert(draft.draft === "12A", "draft missing");
    const remote = draft.stage === "conflict" ? draft : await afterAway.send("buy");
    assert(remote.stage === "conflict", "remote sale ignored");

    const unsafe = JSON.stringify({ version: 999, stage: "unsafe" });
    await local.write(unsafe);
    const guarded = new BookingStore(local, {
      send: () => { throw new Error("unsafe snapshot dispatched an effect"); },
    });
    assert((await guarded.send("resume")).stage === "unsupported", "unknown snapshot accepted");
    assert(await local.read() === unsafe, "future snapshot overwritten");
    await local.write(JSON.stringify({ version: 1, seat: "12A" }));
    assert((await guarded.send("resume")).stage === "selected", "older draft not migrated");
    assert((await guarded.send("offline")).stage === "offline", "missing offline overlay");
    assert((await guarded.send("resume")).draft === "12A", "lost draft after reconnect");
    for (const s of trace) assert(describe(s.stage)[0], "missing accessible status");
    return { trace, cuts: cuts.length, localLoss: true, remoteSale: true, unsafe: true };
  } finally {
    await remove(name);
    await remove(name + "-world");
  }
}

// Same story input as the native host. Collect committed transitions independently
// of the UI's choice to render intermediate states or only the final result.
export async function inspectStory(steps: readonly {
  intent: Intent;
  dropReply: boolean;
  restart: boolean;
}[]) {
  const name = "studio-" + crypto.randomUUID();
  const frames: { screen: Screen; primary: string | null }[] = [];
  const launch = () => new BookingStore(
    new IndexedJournal(name),
    new WorldTransport(new IndexedJournal(name + "-world")),
    { screen(screen) {
      const primary = describe(screen.stage)[2].find(([, action]) =>
        action !== "drop" && action !== "localLoss" && action !== "reset");
      frames.push({ screen, primary: primary?.[1] ?? null });
    } },
  );
  try {
    let store = launch();
    for (const step of steps) {
      if (step.restart) store = launch();
      await store.send(step.intent, step.dropReply);
    }
    return frames;
  } finally {
    await remove(name);
    await remove(name + "-world");
  }
}
