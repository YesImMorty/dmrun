import { el, input, t } from "../tools-host";
import { icon } from "../desk/icons";
import { keyLabel } from "../desk/keys";
import { deskButton, deskIcon } from "../desk/buttons";
import type { EditorHandle } from "./desk-view";
import type { LintIssue } from "./project-types";

const SHOWN = 500;
const SIGNS = { error: "close", warning: "warning", info: "more" } as const;

export function problemsList(ed: EditorHandle): { root: HTMLElement; count: () => string; refresh: () => void; warn: () => void } {
  const field = input("", "search"), rows = el("div", "dk-rows");
  const bar = el("div", "dk-list-bar"), note = el("p", "dk-list-note");
  const root = el("div", "dk-problems", bar, note, rows);
  field.spellcheck = false;
  field.oninput = drawRows;
  refresh();
  return { root, refresh, warn, count: () => ed.state().lintDone ? summary(ed.state().lint) : "" };

  function refresh() {
    const { lint, lintBusy } = ed.state();
    field.placeholder = t("dk_filterProblems");
    field.setAttribute("aria-label", field.placeholder);
    const check = deskButton("warning", t(lintBusy ? "dk_checking" : "dk_check"), ed.act.runLint);
    check.disabled = lintBusy;
    const clear = deskButton("", t("dk_clearMarks"), ed.act.clearLint);
    clear.disabled = !lint.length;
    bar.replaceChildren(
      el("label", "dk-in", icon("search", 14), field), check, clear, el("span", "dk-gap"),
      deskIcon("close", t("dk_close"), () => ed.desk.showList(null)),
    );
    warn();
    drawRows();
  }

  function warn() {
    note.hidden = !ed.state().lintMissesEdits;
    note.textContent = t("dk_lintSavedFile");
  }

  function drawRows() {
    const { lint, lintDone } = ed.state();
    const wanted = field.value.trim().toLowerCase();
    const shown = lint.filter((issue) => !wanted || `${issue.message} ${issue.code} ${issue.path ?? ""}`.toLowerCase().includes(wanted));
    if (!shown.length) {
      rows.replaceChildren(el("p", "dk-empty", t(!lintDone ? "dk_notChecked" : lint.length ? "dk_nothingFound" : "dk_noProblems")));
      return;
    }
    rows.replaceChildren(...shown.slice(0, SHOWN).map((issue) => {
      const row = el(
        "button", `dk-row-line sev-${issue.severity}`, icon(SIGNS[issue.severity] ?? "more", 13),
        el("span", "dk-cut", issue.message), el("span", "dk-note dk-cut", issue.code), el("span", "dk-note", `${issue.x}, ${issue.y}, ${issue.z}`),
      );
      row.type = "button";
      row.title = issue.message;
      row.onclick = () => ed.act.jump(issue.x, issue.y, issue.z);
      return row;
    }));
  }
}

function summary(issues: LintIssue[]): string {
  const count = (name: string) => issues.filter((issue) => issue.severity === name).length;
  const parts = ([["error", "dk_errors"], ["warning", "dk_warnings"], ["info", "dk_notes"]] as const)
    .map(([name, label]) => [count(name), label] as const).filter(([n]) => n).map(([n, label]) => t(label, { n }));
  return parts.join(", ") || "0";
}

export function searchList(ed: EditorHandle): { root: HTMLElement; count: () => string; refresh: () => void } {
  const steps = el("div", "dk-search-steps");
  const root = el("div", "dk-search", ed.search.root, steps);
  ed.search.root.prepend(el("div", "wb-srch-side", ...ed.search.root.querySelectorAll<HTMLElement>(".wb-srch-form, .wb-srch-replace")));
  refresh();
  return { root, refresh, count: () => ed.search.hitCount ? String(ed.search.hitCount) : "" };

  function refresh() {
    const withKey = (label: string, name: "next" | "previous") => {
      const key = keyLabel(ed.desk.keys, name);
      return key ? `${t(label)} (${key})` : t(label);
    };
    const previous = deskIcon("up", withKey("dk_previousHit", "previous"), () => ed.search.step(-1));
    const next = deskIcon("next", withKey("dk_nextHit", "next"), () => ed.search.step(1));
    previous.disabled = next.disabled = !ed.search.hitCount;
    steps.replaceChildren(previous, next, deskIcon("close", t("dk_close"), () => ed.desk.showList(null)));
  }
}
