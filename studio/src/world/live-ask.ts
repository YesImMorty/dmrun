import type { LiveQuestion } from "./live-session";

export type AskedQuestion = LiveQuestion | { do: "push"; map: string; game: string; tiles: number };
export interface LiveFacts {
  managed: boolean;
  paused: boolean;
  /** The server does not answer, so it can not be resumed either */
  lost: boolean;
  name: string;
  /** Without the player of the own game view */
  players: number;
  unpushed: number;
  checkpoints: number;
  object: string;
}
type Line = [key: string, values?: Record<string, string | number>];
export interface Asked {
  title: Line;
  body: Line[];
  confirm: string;
  danger: boolean;
}

/** What to ask before something that others notice or that can not be taken back. Nothing when nobody loses anything */
export function liveQuestion(question: AskedQuestion, facts: LiveFacts): Asked | undefined {
  const { name, players } = facts;
  switch (question.do) {
    case "pause":
      return { title: ["askPause", { name }], body: [["askPauseBody", { n: players }]], confirm: "pause", danger: true };
    case "step": {
      const { ticks } = question;
      return {
        title: ["askPause", { name }], body: [["askStepBody", { n: players, ticks }]], confirm: ticks === 1 ? "step1" : "step10", danger: true,
      };
    }
    case "rewind":
      return { title: ["askRewind", { name: question.name }], body: [["askRewindBody"]], confirm: "rewind", danger: true };
    case "delete":
      return { title: ["askDelete", { name: facts.object || `#${question.id}` }], body: [["askDeleteBody"]], confirm: "deleteNow", danger: true };
    case "end": {
      const lost = losses(facts);
      if (!facts.managed && facts.paused) lost.push([facts.lost ? "endFrozen" : "endResumes"]);
      if (!lost.length) return;
      return facts.managed
        ? { title: ["askStop"], body: lost, confirm: "stop", danger: true }
        : { title: ["askDetach", { name }], body: [...lost, ["endKeeps"]], confirm: "detach", danger: false };
    }
    case "replace": {
      const body: Line[] = [[facts.managed ? "endStops" : facts.paused ? "endFrozen" : "endKeeps"], ...losses(facts)];
      return { title: ["askReplace"], body, confirm: "continue", danger: facts.managed };
    }
    case "push": {
      const { map, game, tiles: n } = question;
      return game
        ? { title: ["askPushOther", { map }], body: [["askPushOtherBody", { game, n }]], confirm: "push", danger: true }
        : { title: ["askPushUnknown", { map }], body: [["askPushUnknownBody", { n }]], confirm: "push", danger: false };
    }
  }
}

function losses({ managed, unpushed, checkpoints, players }: LiveFacts): Line[] {
  const lines: Line[] = [];
  if (unpushed) lines.push(["endUnpushed", { n: unpushed }]);
  if (managed && checkpoints) lines.push(["endCheckpoints", { n: checkpoints }]);
  if (managed && players) lines.push(["endPlayers", { n: players }]);
  return lines;
}
