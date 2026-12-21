import { transition } from "../wasm/meridian_client.js";
import { simulate } from "../wasm/meridian_lab.js";
import { decodeLabResult, decodeScreen } from "./contract.js";
import type { Action as Input, Intent, Reply, Request, Screen, Stage } from "./contract.js";
import { IndexedJournal } from "./journal.js";
import type { Journal } from "./journal.js";

export interface Transport {
  send(effect: Request): Promise<Reply>;
}

export class WorldTransport implements Transport {
  constructor(private readonly authority: Journal) {}
  async send(effect: Request): Promise<Reply> {
    const result = decodeLabResult(simulate(await this.authority.read(), JSON.stringify(effect)));
    await this.authority.write(result.server);
    return result.reply;
  }
}

type Effect = Readonly<{ kind: "persist"; snapshot: string }>
  | Readonly<{ kind: "dispatch"; request: Request }>;

// All domain decisions and navigable state come back from the shared core.
// This reducer is synchronous and produces no I/O.
export function reduce(snapshot: string, input: Input) {
  const screen = decodeScreen(transition(snapshot, JSON.stringify(input)));
  // An older app must leave unknown state intact for a newer build.
  const effects: Effect[] = [];
  if (screen.stage !== "unsupported") effects.push({ kind: "persist", snapshot: screen.snapshot });
  if (screen.effect) effects.push({ kind: "dispatch", request: screen.effect });
  return { screen, effects } as const;
}

export type Boundary = "beforePersist" | "afterPersist" | "beforeDispatch" | "afterDispatch"
  | "beforeResponse" | "afterResponse" | "beforeApply" | "afterApply"
  | "beforeReplyPersist" | "afterReplyPersist";

type Observe = Readonly<{
  boundary?: (point: Boundary) => void;
  screen?: (screen: Screen) => void;
}>;

export class BookingStore {
  private queue: Promise<void> = Promise.resolve();

  constructor(
    protected readonly local: Journal,
    private readonly transport: Transport,
    private readonly observe: Observe = {},
  ) {}

  send(intent: Intent, dropReply = false): Promise<Screen> {
    const task = this.queue.then(() => this.run(intent, dropReply));
    this.queue = task.then(() => {}, () => {});
    return task;
  }

  protected async commit(screen: Screen, applying = false): Promise<void> {
    this.observe.boundary?.(applying ? "beforeReplyPersist" : "beforePersist");
    await this.local.write(screen.snapshot);
    this.observe.boundary?.(applying ? "afterReplyPersist" : "afterPersist");
    this.observe.screen?.(screen);
  }

  private async run(intent: Intent, dropReply: boolean): Promise<Screen> {
    let snapshot = await this.local.read();
    let input: Input = { version: 1, intent };
    const mark = this.observe.boundary;
    // One reconciliation read may produce one retry with the original key.
    for (let step = 0; step < 4; step++) {
      const applying = !("intent" in input);
      if (applying) mark?.("beforeApply");
      const { screen, effects } = reduce(snapshot, input);
      if (applying) mark?.("afterApply");
      let followup: Input | undefined;
      for (const effect of effects) {
        switch (effect.kind) {
          case "persist":
            await this.commit(screen, applying);
            snapshot = effect.snapshot;
            break;
          case "dispatch": {
            mark?.("beforeDispatch");
            const response = this.transport.send(effect.request);
            mark?.("afterDispatch");
            const reply = await response;
            mark?.("beforeResponse");
            if (dropReply) {
              followup = { version: 1, intent: "lost" };
              dropReply = false;
            } else {
              followup = reply;
              mark?.("afterResponse");
            }
            break;
          }
        }
      }
      if (!followup) return screen;
      input = followup;
    }
    throw new Error("Reconciliation did not converge");
  }
}

type Button = readonly [label: string, action: Intent | "reset" | "drop"];
type Presentation = readonly [status: string, detail: string, buttons: readonly Button[]];

export function describe(stage: Stage): Presentation {
  switch (stage) {
    case "browsing":
      return ["Choose your seat", "Try a purchase where the airline receives payment but the reply disappears.", [["Select 12A", "select"]]];
    case "selected":
      return ["12A selected", "Your choice is saved on this device. The seat is still available to others.", [["Buy · lose reply", "drop"], ["Buy normally", "buy"]]];
    case "pending":
      return ["Checking your booking", "The original request is saved. You can safely reload.", [["Check purchase", "resume"]]];
    case "unknown":
      return ["Reply lost", "The airline may already have your order. Reload or check the original request before paying again.", [["Check purchase", "resume"]]];
    case "confirmed":
      return ["12A confirmed", "The airline verified your order. Try removing this device’s copy and recovering the order.", [["Simulate data loss", "localLoss"]]];
    case "reauthenticate":
      return ["Sign in to recover", "Local changes may be lost. Reconnect your simulated account to look up the original order.", [["Sign in again", "signIn"]]];
    case "offline":
      return ["Offline", "Reconnect to check the saved request.", [["Reconnect", "resume"]]];
    case "expired":
      return ["Hold expired", "The reservation deadline passed before payment.", []];
    case "declined":
      return ["Payment declined", "The airline released your seat.", []];
    case "stale":
      return ["Offer changed", "Review a new price before purchasing.", []];
    case "conflict":
      return ["12A taken", "Another traveler bought the seat while this device was away.", []];
    case "unsupported":
      return ["Update required", "This version cannot safely resume the booking. No new purchase was sent.", []];
  }
  const unreachable: never = stage;
  return unreachable;
}

export function bookingCard(root: HTMLElement, run: (action: Button[1]) => void) {
  const status = document.createElement("p");
  status.className = "booking-status";
  status.setAttribute("role", "status");
  const details = document.createElement("p");
  details.className = "booking-details";
  const controls = document.createElement("div");
  controls.className = "booking-controls";
  const preview = document.createElement("details");
  const label = document.createElement("summary");
  label.textContent = "Visual overrides only · No booking actions";
  const list = document.createElement("dl");
  const stages: readonly Stage[] = [
    "browsing", "selected", "pending", "unknown", "confirmed", "offline",
    "expired", "declined", "stale", "conflict", "unsupported", "reauthenticate",
  ];
  for (const stage of stages) {
    const [title, message] = describe(stage);
    const term = document.createElement("dt");
    const definition = document.createElement("dd");
    term.textContent = title;
    term.dataset["stage"] = stage;
    definition.textContent = message;
    list.append(term, definition);
  }
  preview.append(label, list);
  root.replaceChildren(status, details, controls, preview);

  function render([heading, message, actions]: Presentation): void {
    status.textContent = heading;
    details.textContent = message;
    const buttons: Button[] = [...actions, ["Reset scenario", "reset"]];
    controls.replaceChildren(...buttons.map(([label, action]) => {
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = label;
      button.onclick = () => void run(action);
      return button;
    }));
  }

  return { render, controls };
}

export async function mountBooking(root: HTMLElement): Promise<void> {
  const local = new IndexedJournal("meridian-lab-client");
  // Isolate the synthetic authority so losing the device snapshot does not
  // delete a prior purchase. Resetting the lab intentionally clears both.
  const authority = new IndexedJournal("meridian-lab-world");
  const { render, controls } = bookingCard(root, run);
  const store = new BookingStore(local, new WorldTransport(authority));
  let tail = Promise.resolve();
  function run(action: Button[1]): Promise<void> {
    const focus = controls.contains(document.activeElement);
    controls.querySelectorAll("button").forEach(b => b.disabled = true);
    // Serialize synthetic account operations across tabs, including resets.
    tail = tail.then(async () => { await navigator.locks.request("meridian-booking", async () => {
      if (action === "reset") {
        await authority.clear();
        await local.clear();
        action = "resume";
      }
      if (action === "localLoss") await local.clear();
      if (action === "resume" && !(await local.read()) && await authority.read()) action = "localLoss";
      const screen = await store.send(action === "drop" ? "buy" : action, action === "drop");
      render(describe(screen.stage));
    }); }).catch(() => {
      render(["Could not restore", "Check browser storage and retry before starting a new purchase.", [["Check purchase", "resume"]]]);
    }).finally(() => {
      if (focus) controls.querySelector("button")?.focus();
    });
    return tail;
  }

  document.addEventListener("visibilitychange", () => {
    void run(document.hidden ? "background" : "resume");
  });
  await run("resume");
}
