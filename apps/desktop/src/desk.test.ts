import { describe, expect, it } from "vitest";
import type { Standing } from "./bridge";
import { busy, emptyDesk, notAdded, pageOf, reduceDesk, runsIn, sentence } from "./desk";
import type { Desk, DeskEvent } from "./desk";

const standing = (over: Partial<Standing> = {}): Standing => ({
  kind: "connected", name: "Den PC", server: "https://remote.example.com", by_service: false, online: true, access: true, files: true, after_restart: "signed_in",
  asking: null, problem: "", not_told: false, connected: [], service_version: "", verification_code: "", can_have_service: false, no_service_why: "", busy: "", ...over,
});
const is = (over: Partial<Standing> = {}): DeskEvent => ({ event: "standing", now: standing(over) });
const run = (...events: DeskEvent[]): Desk => events.reduce(reduceDesk, emptyDesk);
const start = (id: number, what: "add" | "service" | "setup" | "leave" | "access" | "files", on?: boolean): DeskEvent => ({ event: "start", id, what, blocks: true, on });
const own = (id: number, what: "access" | "files" | "remove" | "answer", on?: boolean): DeskEvent => ({ event: "start", id, what, blocks: false, on });
const error = (code: string, message: string, session_id: string | null = null): DeskEvent => ({ event: "error", code, message, session_id });

describe("setting up the service", () => {
  const asked = run(is({ can_have_service: true }), start(1, "setup"));

  it("is one action, also when the service is there and not added yet", () => {
    const half = reduceDesk(asked, is({ can_have_service: true, service_version: "0.11.0" }));
    expect(busy(half)).toBe(true);
    expect(sentence(half)).toBe(sentence(asked));
    expect(sentence(half)).toContain("Setting up the service");
    expect(busy(reduceDesk(half, is({ by_service: true, service_version: "0.11.0" })))).toBe(false);
  });

  it("tells a late reason whatever is shown by then", () => {
    const half = reduceDesk(asked, is({ can_have_service: true, service_version: "0.11.0" }));
    const failed = reduceDesk(half, { event: "rejected", id: 1, what: "setup", text: "The administrator said no." });
    expect(busy(failed)).toBe(false);
    expect(failed.failed).toEqual({ what: "setup", text: "The administrator said no." });
    // The app's own core starts again after that: the reason stays.
    const back = [is({ kind: "not_connected" }), is()].reduce(reduceDesk, failed);
    expect(back.failed?.text).toBe("The administrator said no.");
  });

  it("has not worked when the service ended again before its reason came", () => {
    const ended = is({ kind: "service_stopped", by_service: true });
    const half = reduceDesk(asked, ended);
    expect(busy(half)).toBe(true);
    const failed = [{ event: "rejected", id: 1, what: "setup", text: "It does not say that it shares this computer." } as const, ended].reduce(reduceDesk, half);
    expect(failed.failed?.text).toBe("It does not say that it shares this computer.");
    expect(reduceDesk(failed, is({ by_service: true })).failed).toBeNull();
  });

  it("goes on for as long as the app says so, also when this window did not start it", () => {
    expect(sentence(run(is({ busy: "setup" })))).toContain("Setting up the service");
    expect(sentence(run(is({ busy: "asked" })))).toBe("Waiting for the administrator.");
    expect(sentence(run(is()))).toBe("");
  });
});

describe("one action at a time that needs an administrator", () => {
  it("does not start a second one", () => {
    const first = run(is({ by_service: true, access: false }), start(1, "access", true));
    expect(reduceDesk(first, start(2, "files", false))).toBe(first);
    const elsewhere = run(is({ busy: "asked" }));
    expect(reduceDesk(elsewhere, start(1, "service"))).toBe(elsewhere);
  });

  it("shows what was asked for until it is so, and goes back after a no", () => {
    const first = run(is({ by_service: true, access: false }), start(1, "access", true));
    expect(first.wanted).toEqual({ access: true });
    expect(runsIn(first, "access")).toBe("Waiting for the administrator.");
    expect(runsIn(first, "files")).toBe("");
    const done = reduceDesk(first, is({ by_service: true, access: true }));
    expect(done.wanted).toEqual({});
    expect(busy(done)).toBe(false);
    const no = reduceDesk(first, { event: "rejected", id: 1, what: "access", text: "Nobody agreed." });
    expect(no.wanted).toEqual({});
    expect(no.failed?.text).toBe("Nobody agreed.");
  });

  it("is not told that the administrator is waited for once the call is back", () => {
    const back = run(is({ kind: "service_stopped", by_service: true }), start(1, "service"), { event: "begun", id: 1 });
    expect(busy(back)).toBe(true);
    expect(sentence(back)).not.toContain("Waiting for the administrator");
    expect(busy(reduceDesk(back, is({ by_service: true })))).toBe(false);
    expect(busy(reduceDesk(back, { event: "settled", id: 1, what: "service" }))).toBe(false);
  });

  it("does not take the end of an older action for its own", () => {
    const second = run(is({ kind: "not_added" }), start(1, "add"), error("NETWORK", "No answer."), start(2, "add"));
    expect(busy(reduceDesk(second, { event: "settled", id: 1, what: "add" }))).toBe(true);
    expect(reduceDesk(second, { event: "begun", id: 1 }).running?.begun).toBe(false);
  });
});

describe("what the core says went wrong", () => {
  it("leaves out what is about a session", () => {
    const repairing = run(is({ kind: "service_stopped", by_service: true }), start(1, "service"));
    expect(reduceDesk(repairing, error("SESSION_LOST", "The connection was lost.", "s1"))).toBe(repairing);
  });

  it("is no answer to something that the core does not do", () => {
    const repairing = run(is({ kind: "service_stopped", by_service: true }), start(1, "service"));
    expect(reduceDesk(repairing, error("STORAGE", "Disk full."))).toBe(repairing);
    expect(run(is(), error("STORAGE", "Disk full.")).failed).toBeNull();
  });

  it("puts a switch back that could not be saved, and says why", () => {
    const failed = run(is({ access: false }), own(1, "access", true), error("STORAGE", "Could not save the setting: disk full"));
    expect(failed.wanted).toEqual({});
    expect(failed.failed).toEqual({ what: "access", text: "Could not save the setting: disk full" });
  });

  it("says so too when the switch had already moved", () => {
    const failed = run(is({ files: false }), own(1, "files", true), { event: "begun", id: 1 }, is({ files: true }), error("STORAGE", "Could not save the setting."));
    expect(failed.failed?.what).toBe("files");
    const long = run(is({ files: false }), own(1, "files", true), is({ files: true }), { event: "settled", id: 1, what: "files" }, error("STORAGE", "Later."));
    expect(long.failed).toBeNull();
  });

  it("keeps why a request ended when the page changes back", () => {
    for (const kind of ["not_added", "removed"] as const) {
      const ended = run(is({ kind }), start(1, "add"), is({ kind: "asking" }), error("JOIN_REJECTED", "The request was rejected."), is({ kind }));
      expect(ended.failed, kind).toEqual({ what: "add", text: "The request was rejected." });
      expect(busy(ended), kind).toBe(false);
    }
  });

  it("knows a request that an earlier start of the app had sent", () => {
    expect(run(is({ kind: "starting" }), error("JOIN_TIMEOUT", "There was no answer in time.")).failed?.what).toBe("add");
  });

  it("leaves an old no behind when this computer asks again, also from another window", () => {
    const no = { event: "error", code: "JOIN_REJECTED", message: "The request was rejected.", session_id: null } as const;
    const after = reduceDesk(reduceDesk(emptyDesk, { event: "standing", now: standing({ kind: "asking" }) }), no);
    const idle = reduceDesk(after, { event: "standing", now: standing({ kind: "not_added" }) });
    expect(idle.failed?.text).toBe("The request was rejected.");
    expect(reduceDesk(idle, { event: "standing", now: standing({ kind: "asking" }) }).failed).toBeNull();
    expect(reduceDesk(idle, { event: "seen" }).failed).toBeNull();
  });
  it("keeps what went wrong at the start until it is known how the computer stands", () => {
    const early = error("STORE", "Accepted, but not saved.");
    const told = { what: "add", text: "Accepted, but not saved." };
    expect(run(early, is({ kind: "not_added" })).failed).toEqual(told);
    expect(run(early, is({ kind: "starting" }), is({ kind: "not_connected" }), is({ kind: "removed" })).failed).toEqual(told);
    expect(run(is({ kind: "starting" }), early, is({ kind: "not_added" })).failed).toEqual(told);
    // It works: that error was about something else.
    expect(run(early, is(), is({ kind: "removed" })).failed).toBeNull();
    expect(run(early, is({ kind: "not_connected" }), own(1, "files", false), is({ kind: "removed" })).failed).toBeNull();
  });

  it("tells that a computer was not removed completely, on the page that comes then", () => {
    const left = run(is(), own(1, "remove"), error("STORE", "Could not be removed completely."), is({ kind: "not_added" }));
    expect(left.failed).toEqual({ what: "remove", text: "Could not be removed completely." });
  });
});

describe("the page with the address", () => {
  const typed = run(is({ kind: "not_added", problem: "Rejected." }), { event: "typed", form: { address: "https://other.example.com", service: false } });

  it("keeps what was typed while it is asked and after a no", () => {
    const failed = [start(1, "add"), is({ kind: "asking" }), error("JOIN_REJECTED", "No."), is({ kind: "not_added" })].reduce(reduceDesk, typed);
    expect(failed.form).toMatchObject({ address: "https://other.example.com", service: false });
    const added = [start(2, "add"), is({ kind: "connected" })].reduce(reduceDesk, failed);
    expect(added.form).toEqual(emptyDesk.form);
    expect(added.failed).toBeNull();
  });

  it("does not leave the reason of the last try under a new address", () => {
    const failed = run(is({ kind: "not_added" }), start(1, "add"), error("NETWORK", "No answer."));
    expect(notAdded(failed, "this PC")).toBe("This PC was not added: No answer.");
    expect(notAdded(reduceDesk(failed, { event: "typed", form: { address: "x" } }), "this PC")).toBe("");
    expect(notAdded(run(is({ kind: "not_added", problem: "Rejected." })), "this PC")).toBe("This PC was not added: Rejected.");
    expect(notAdded(typed, "this PC")).toBe("");
    // The service's next try fails for the same reason: that is news again.
    const again = [start(1, "add"), is({ kind: "asking", by_service: true }), is({ kind: "not_added", problem: "Rejected." })].reduce(reduceDesk, typed);
    expect(notAdded(again, "this PC")).toBe("This PC was not added: Rejected.");
  });

  it("does not bring an old reason back under a request that the app made and a person took back", () => {
    const old = is({ kind: "not_added", problem: "Rejected." });
    const asked = run(old, start(1, "add"), is({ kind: "asking" }), { event: "begun", id: 1 });
    const back = [own(2, "answer"), { event: "begun", id: 2 } as const, old].reduce(reduceDesk, asked);
    expect(notAdded(back, "this PC")).toBe("");
    expect(notAdded(reduceDesk(back, { event: "settled", id: 1, what: "add" }), "this PC")).toBe("");
    expect(notAdded(reduceDesk(back, is({ kind: "not_added", problem: "No answer in time." })), "this PC")).toBe("This PC was not added: No answer in time.");
  });

  it("says why the service was not added when the app shares the computer again", () => {
    const ended = run(is({ kind: "removed" }), { event: "again", open: true }, start(1, "add"), is({ kind: "asking", by_service: true }), { event: "begun", id: 1 },
      is({ kind: "removed", problem: "Rejected." }));
    expect(pageOf(ended)).toBe("first");
    expect(notAdded(ended, "this PC")).toBe("This PC was not added: Rejected.");
  });

  it("keeps what was typed for a removed computer that does not know it for a moment", () => {
    const removed = is({ kind: "removed", by_service: true });
    const away = is({ kind: "not_connected", by_service: true });
    const typing = run(removed, { event: "again", open: true }, { event: "typed", form: { address: "https://new.example.com", unattended: false } });
    const back = [away, removed].reduce(reduceDesk, typing);
    expect(back.form).toEqual(typing.form);
    expect(pageOf(back)).toBe("first");
    // The call that still runs, and its reason.
    const running = [start(1, "add"), away].reduce(reduceDesk, typing);
    expect(busy(running)).toBe(true);
    const no = [{ event: "rejected", id: 1, what: "add", text: "Nobody agreed." } as const, away, removed].reduce(reduceDesk, running);
    expect(notAdded(no, "this PC")).toBe("This PC was not added: Nobody agreed.");
  });

  it("starts from the beginning once the computer was accepted, also before it is online", () => {
    const typing = run(is({ kind: "removed" }), { event: "again", open: true }, { event: "typed", form: { address: "https://new.example.com" } }, start(1, "add"), is({ kind: "asking" }));
    expect(reduceDesk(typing, is({ kind: "not_connected" })).form).toEqual(emptyDesk.form);
    // Not accepted: a computer that was started again learns only later that it is still removed.
    const no = [error("JOIN_REJECTED", "Rejected."), is({ kind: "not_connected" }), is({ kind: "removed" })].reduce(reduceDesk, typing);
    expect(no.form.address).toBe("https://new.example.com");
    expect(notAdded(no, "this PC")).toBe("This PC was not added: Rejected.");
    const service = [is({ kind: "asking", by_service: true }), is({ kind: "not_connected" })].reduce(reduceDesk, typing);
    expect(service.form.address).toBe("https://new.example.com");
  });

  it("starts with both boxes ticked, also for a removed computer with access off", () => {
    const open = run(is({ kind: "removed", access: false }), { event: "typed", form: { unattended: false, service: false } }, { event: "again", open: true });
    expect(open.form).toMatchObject({ unattended: true, service: true });
  });

  it("says a reason once, and says another failure in its own words", () => {
    const both = run(is({ kind: "not_added", problem: "Rejected." }), start(1, "add"), { event: "rejected", id: 1, what: "add", text: "No answer." });
    expect(notAdded(both, "this PC")).toBe("This PC was not added: No answer.");
    expect(notAdded(run(is(), own(1, "remove"), error("STORE", "Not complete."), is({ kind: "not_added" })), "this PC")).toBe("Not complete.");
  });

  it("opens for a removed computer, and closes again", () => {
    const removed = run(is({ kind: "removed" }));
    expect(pageOf(removed)).toBe("main");
    const open = reduceDesk(removed, { event: "again", open: true });
    expect(pageOf(open)).toBe("first");
    expect(pageOf(reduceDesk(open, { event: "again", open: false }))).toBe("main");
    // Added again meanwhile: nothing to fill in.
    expect(pageOf(reduceDesk(open, is()))).toBe("main");
    expect(pageOf(reduceDesk(reduceDesk(open, is()), is({ kind: "removed" })))).toBe("main");
  });

  it("says what is waited for, step by step", () => {
    const looking = run(is({ kind: "not_added" }), start(1, "add"));
    expect(sentence(looking)).toContain("Looking at the server");
    expect(sentence(reduceDesk(looking, is({ kind: "not_added", busy: "asked" })))).toBe("Waiting for the administrator.");
    expect(sentence(reduceDesk(looking, { event: "begun", id: 1 }))).toBe("Asking the server.");
  });
});

describe("which page is shown", () => {
  it("has the question about the code as a page of its own, for this app only", () => {
    const asking = { server: "http://192.168.1.20:8080", code: "1234 5678" };
    expect(pageOf(emptyDesk)).toBe("main");
    expect(pageOf(run(is({ kind: "not_added" })))).toBe("first");
    expect(pageOf(run(is({ kind: "asking", asking })))).toBe("asking");
    expect(pageOf(run(is({ kind: "asking", asking: { ...asking, confirm: true } })))).toBe("confirm");
    expect(pageOf(run(is({ kind: "asking", by_service: true, asking: { ...asking, confirm: true } })))).toBe("asking");
  });
});
