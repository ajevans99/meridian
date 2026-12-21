// Imported explicitly by the local Studio driver. No listener in the gallery.
import { BookingStore, WorldTransport, bookingCard, describe, reduce } from "./booking.js";
import { isReply, isScreen } from "./contract.js";
import type { Action, Screen } from "./contract.js";
import { IndexedJournal } from "./journal.js";
import { accepts, studioStories } from "./studio-message.js";
import type { StudioMessage } from "./studio-message.js";

type Frame = { message: StudioMessage; screen: Screen; authority: string };

class StudioStore extends BookingStore {
  async advance(input: Action): Promise<Screen> {
    const { screen } = reduce(await this.local.read(), input);
    if (screen.stage === "unsupported") throw Error("Unsupported Studio snapshot");
    await this.commit(screen);
    return screen;
  }

  async rewind(saved: Frame, session: string): Promise<Screen> {
    if (!accepts(saved.message, session, 0) || !isScreen(saved.screen) || saved.authority !== "") {
      throw Error("Invalid selection checkpoint");
    }
    await this.commit(saved.screen);
    return saved.screen;
  }
}

export async function step(session: string, message: StudioMessage) {
  if (location.hostname !== "127.0.0.1" || !/^[a-f0-9]{32}$/.test(session)) throw Error("Local lab only");
  const name = "studio-" + session;
  const db = (key: string) => new IndexedJournal(name + "-" + key);
  return navigator.locks.request(name, async () => {
    const cursor = db("cursor");
    const wire = await cursor.read();
    const previous: Frame | null = wire ? JSON.parse(wire) : null;
    if (!accepts(message, session, previous?.message.sequence ?? 0)) return null;

    const branch = message.generation === 3 ? "fork" : "baseline";
    const world = db(branch + "-world");
    const transport = new WorldTransport(world);
    const store = new StudioStore(db(branch), transport);
    const checkpoint = db("selected");
    const mailbox = db("mailbox");
    let screen: Screen;
    switch (message.action) {
      case "select":
      case "buy":
        screen = await store.advance({ version: 1, intent: message.action });
        break;
      case "restore":
        screen = await store.advance({ version: 1, intent: "resume" });
        break;
      case "deliver":
      case "lose": {
        const { source, reply } = JSON.parse(await mailbox.read());
        if (!previous || !accepts(source, session, previous.message.sequence - 1)
            || !isReply(reply) || reply.id !== previous.screen.effect?.id) return null;
        screen = await store.advance(message.action === "lose" ? { version: 1, intent: "lost" } : reply);
        break;
      }
      case "rewind":
        if (await world.read()) throw Error("Branch already used");
        screen = await store.rewind(JSON.parse(await checkpoint.read()), session);
        break;
      default: {
        const missing: never = message.action;
        throw Error(missing);
      }
    }
    if (screen.effect) {
      const reply = await transport.send(screen.effect);
      await mailbox.write(JSON.stringify({ source: message, reply }));
    }
    const presentation = describe(screen.stage);
    const primary = presentation[2].find(([, a]) => !["drop", "localLoss", "reset"].includes(a));
    const frame = { message, screen, primary: primary?.[1] ?? null, authority: await world.read() };
    if (message.action === "select") await checkpoint.write(JSON.stringify(frame));
    await cursor.write(JSON.stringify(frame));

    const root = document.getElementById("booking")!;
    bookingCard(root, () => {}).render(presentation);
    root.querySelectorAll("button").forEach(button => button.disabled = true);
    // Preview edits never enter the semantic command stream.
    Object.entries(studioStories).forEach(([stage, story]) => {
      const label = root.querySelector(`dt[data-stage="${stage}"]`);
      if (label && story.startsWith("preview.")) label.append(" · Visual override · " + story);
    });
    root.dataset["session"] = message.session;
    root.dataset["generation"] = String(message.generation);
    root.dataset["sequence"] = String(message.sequence);
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    return frame;
  });
}
