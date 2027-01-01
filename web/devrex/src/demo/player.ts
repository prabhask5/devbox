// Plays the journeys. One is a list of steps that are done one after another, each by the hand and on
// the page there is. To get to a part in the middle, everything before it is really done, at once and
// under a card with the part's name; going back is the same, from the beginning.
import { hold, real, rush, watched } from "./clock.ts";
import { doesOf } from "./hand.ts";
import type { Hand, Journey } from "./hand.ts";
import { goesBack, lengthsOf, measure, partOf, partsOf, readingTime } from "./parts.ts";
import type { Measure, Part } from "./parts.ts";
import { keep, read } from "./kept.ts";
import type { World } from "./world.ts";

export interface Playing {
  journey: number;
  step: number;
  /** It stands still. */
  held: boolean;
  /** It is on its way somewhere, under a card. */
  going: boolean;
  /** What the card says. */
  card?: Card | undefined;
}
export interface Card {
  name: string;
  says: string;
}
export interface Left {
  journey: number;
  part: number;
}
/** What the player is given: the app it plays on. */
export interface Stage {
  journeys: Journey[];
  hand: Hand;
  /** Everything is as it was at the beginning of this one. */
  anew: (j: Journey) => World;
  changed: () => void;
  /** The last one has come to its end. */
  ended: () => void;
}

/** The card lies there for so long at least: a part's name is read faster than a journey's. */
const PART_MS = 700;
const JOURNEY_MS = 1900;
/** The card is there, or gone. */
const FADE_MS = 220;
const LEFT = "devrex-demo-left";
/** From here on the page has a sidebar, and the bar of the demo stands in the middle. */
/** A phone on its side is none: there it asks to be turned, and what is under that stays as it was. */
const wide = (): boolean =>
  matchMedia(
    "(min-width: 900px) and (min-height: 501px), (min-width: 900px) and (pointer: fine), (min-width: 1000px)",
  ).matches;
const really = (ms: number): Promise<void> => new Promise((done) => real.setTimeout(done, ms));
const rest = (ms: number): Promise<void> => new Promise((done) => setTimeout(done, ms));

/** A phone on its side asks to be turned, and nothing is seen of the journey: it waits, as it does where somebody
 * stopped it. Asked at every turn, and whenever a journey begins. */
const SIDE =
  "(orientation: landscape) and (min-width: 540px) and (max-height: 500px) and (pointer: coarse)";

export class Player {
  playing: Playing | undefined;
  parts: Part[] = [];
  /** What could not be done, how long each step took, and each jump: the tests and lengths.ts look
   * here. */
  readonly missed: string[] = [];
  readonly took: Record<string, number[]> = {};
  readonly jumps: { journey: string; step: number; ms: number }[] = [];
  private measured: Measure = { ends: [], far: () => 0, into: () => 0 };
  /** Counts what was started: one that is no longer the last stops at its next step. */
  private turn = 0;
  private began = 0;
  private goal: number | undefined;
  private asked = 0;

  constructor(private readonly on: Stage) {
    window.matchMedia(SIDE).addEventListener("change", () => {
      if (this.playing) this.stands();
    });
  }

  private say(change: Partial<Playing>): void {
    this.playing = { journey: 0, step: 0, held: false, going: false, ...this.playing, ...change };
    this.on.changed();
  }
  private readonly spent = (): number =>
    this.playing?.going === true ? 0 : watched() - this.began;
  /** The step that is on, or that it is on its way to. */
  at = (): number => this.goal ?? this.playing?.step ?? 0;
  /** How far it is just now, from 0 to 1. */
  far = (): number => (this.playing === undefined ? 0 : this.measured.far(this.at(), this.spent()));
  ends = (): number[] => this.measured.ends;
  part = (): number => partOf(this.parts, this.at());
  /** Whether going back goes to the one before, and does not begin this one again. */
  early(what: "part" | "journey"): boolean {
    return (
      (what === "part" || this.part() === 0) &&
      goesBack(this.measured.into(this.at(), this.spent()))
    );
  }

  start(journey: number, part = 0): void {
    const j = this.on.journeys[journey];
    if (j === undefined) return;
    this.parts = partsOf(j.steps);
    this.measured = measure(this.parts, lengthsOf(j, wide()));
    void this.play(j, journey, this.parts[part]?.from ?? 0);
  }
  goTo(part: number): void {
    const to = this.parts[part]?.from;
    if (this.playing === undefined || to === undefined) return;
    if (to === 0 || to <= this.playing.step) {
      this.start(this.playing.journey, part);
      return;
    }
    // It is further on: what is between is done from here.
    this.asked = real.now();
    this.say({ card: this.card(this.playing.journey, to), held: false, going: true });
    if (this.goal === undefined) {
      hold(false);
      const mine = this.turn;
      // Once nothing is seen of it.
      void really(FADE_MS).then(() => {
        if (mine === this.turn && this.goal !== undefined) this.hurries(true);
      });
    }
    this.goal = to;
    this.on.changed();
  }
  back(what: "part" | "journey"): void {
    if (this.playing === undefined) return;
    const by = this.early(what) ? 1 : 0;
    if (what === "part") this.goTo(Math.max(0, this.part() - by));
    else this.start(Math.max(0, this.playing.journey - by));
  }
  next(what: "part" | "journey"): void {
    if (this.playing === undefined) return;
    if (what === "part") this.goTo(this.part() + 1);
    else this.start(this.playing.journey + 1);
  }
  /** Everything stands still, or goes on. */
  stand(is: boolean): void {
    if (this.playing === undefined) return;
    if (!this.playing.going) hold(is);
    this.say({ held: is });
  }
  private stands(): void {
    hold(window.matchMedia(SIDE).matches || (this.playing?.held === true && !this.playing.going));
  }
  /** Ends it, and leaves one where one is. */
  stop(): void {
    if (this.playing === undefined) return;
    keep(LEFT, { journey: this.playing.journey, part: this.part() } satisfies Left);
    this.end();
  }
  static readonly left = (): Left | undefined => read<Left>(LEFT);
  isLast = (): boolean => this.playing?.journey === this.on.journeys.length - 1;

  private end(): void {
    this.turn++;
    this.goal = undefined;
    this.hurries(false);
    hold(false);
    this.playing = undefined;
    this.on.changed();
  }
  private hurries(is: boolean): void {
    rush(is);
    this.on.hand.fast = is;
  }
  private card(journey: number, step: number): Card {
    const all = this.on.journeys;
    const j = all[journey];
    if (step === 0)
      return {
        name: j?.name ?? "",
        says: `${String(journey + 1)} of ${String(all.length)}\n${j?.says ?? ""}`,
      };
    const part = partOf(this.parts, step);
    return {
      name: this.parts[part]?.name ?? "",
      says: `Part ${String(part + 1)} of ${String(this.parts.length)}\n${j?.name ?? ""}`,
    };
  }

  private async play(j: Journey, journey: number, to: number): Promise<void> {
    const mine = ++this.turn;
    const last = (): boolean => mine === this.turn;
    const { hand } = this.on;
    const quick = (): boolean => this.goal !== undefined;
    const there = (i: number): boolean => this.goal !== undefined && i >= this.goal;
    this.goal = to;
    this.asked = real.now();
    this.hurries(false);
    hold(false);
    keep(LEFT, undefined);
    this.playing = { journey, step: 0, held: false, going: true, card: this.card(journey, to) };
    this.on.changed();
    await really(FADE_MS);
    if (!last()) return;
    const w = this.on.anew(j);
    this.hurries(true);
    this.stands();
    await hand.rest();
    const took: number[] = [];
    this.took[j.id] = took;
    const small = wide() ? "phone" : "computer";
    for (const [i, s] of j.steps.entries()) {
      if (there(i)) await this.arrives(j, last);
      if (!last()) return;
      if (s.on === small) {
        took[i] = 0;
        continue;
      }
      if (!quick()) this.began = watched();
      this.say({ step: i });
      if (!quick()) await rest(readingTime(s.says));
      for (const p of doesOf(s)) {
        if (!last()) return;
        if (!(await hand.do(p)) && last())
          this.missed.push(
            `“${j.name}”, step ${String(i + 1)}: ${JSON.stringify(p)} is not there.`,
          );
        await hand.rest();
      }
      // What goes on by itself is watched to its end.
      const end = watched() + 60_000;
      while (last() && s.until?.(w) === false) {
        if (watched() > end) {
          this.missed.push(`“${j.name}”, step ${String(i + 1)}: it does not come to its end.`);
          break;
        }
        await rest(quick() ? 30 : 100);
      }
      if (!last()) return;
      if (!quick()) took[i] = Math.round(this.spent());
    }
    await rest(1500);
    if (!last()) return;
    if (journey + 1 < this.on.journeys.length) {
      this.start(journey + 1);
      return;
    }
    this.end();
    this.on.ended();
  }
  /** It is where it was going: the card goes away, and it goes on from here as it is meant. */
  private async arrives(j: Journey, last: () => boolean): Promise<void> {
    await this.on.hand.rest();
    if (!last()) return;
    this.hurries(false);
    const ms = real.now() - this.asked;
    const step = this.goal ?? 0;
    this.jumps.push({ journey: j.id, step, ms: Math.round(ms) });
    await really(Math.max(0, (step > 0 ? PART_MS : JOURNEY_MS) - ms));
    if (!last()) return;
    this.goal = undefined;
    this.began = watched();
    this.say({ step, going: false, card: undefined });
    this.stands();
    await rest(FADE_MS);
  }
}
