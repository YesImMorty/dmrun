import type { Context } from "../context";
import { clock } from "../server-state";
import { action, api, confirmModal, copy, el, input, numeric, run, select, t, toast } from "../tools-host";
import type { AuditEntry, StudioRole, TokenSummary } from "../types";
import { deskButton, deskIcon } from "./buttons";
import { icon } from "./icons";
import { bar, pageFrame } from "./page-frame";

const ROLES: StudioRole[] = ["owner", "operator", "moderator", "developer", "viewer"];
const HOURS = [0, 24, 168, 720, 2160];
const time = (ms?: number | null) => ms ? clock(document.documentElement.lang, ms) : "-";
const role = (name: string) => ROLES.includes(name as StudioRole) ? t("role_" + name) : name;

export function accessPage(ctx: Context) {
  const { signal, can, root } = ctx, me = ctx.info.principal;
  const manage = can("manage_access") && !api.demo, audit = can("view_audit") && !api.demo;
  const parts = el("div", "dk-acc-parts"), side = el("div", "dk-pane dk-acc-side");
  const names = new Map(ctx.instances.map(({ id, name }) => [id, name]));
  const scope = (ids?: string[]) => ids?.length ? ids.map((id) => names.get(id) ?? id).join(", ") : t("pg_allServers");
  const rows = el("div", "dk-acc-rows");
  let tokens: TokenSummary[] = [], chosen = "", secret: { value: string; id: string } | undefined;
  let refreshAudit = async () => {};

  const main = el("div", "dk-srv-main", el("header", "dk-srv-head", icon("access", 16), el("h1", "dk-cut", t("dk_access")),
    me && el("p", "dk-srv-line", t("pg_you", { name: me.label, role: role(me.role), servers: scope(me.allowed_instances) }))), parts);
  root.classList.add("dk-srv");
  if (manage) parts.append(tokenList());
  if (audit) parts.append(auditLog());
  if (!manage && !audit) parts.append(el("p", "dk-empty", t(api.demo ? "pg_accessDemo" : "pg_noAccess")));
  const frame = pageFrame(signal, main, manage ? { right: { id: "token", icon: "access", label: "pg_token", body: side } } : {});
  root.append(...frame.nodes);
  if (manage) {
    drawSide();
    run(loadTokens);
  }

  function tokenList() {
    const create = deskButton("plus", t("pg_newToken"), () => choose(""), "dk-btn primary");
    return el("section", "dk-srv-col", bar(t("pg_tokens"), create, deskIcon("refresh", t("refresh"), () => run(loadTokens), 14)),
      head("dk-acc-token", "pg_name", "pg_role", "srv_state", "dk_servers", "pg_lastUsed", "pg_expires"), rows);
  }

  async function loadTokens() {
    const { tokens: list = [] } = await api.request<{ tokens: TokenSummary[] }>("access/tokens", { signal });
    if (signal.aborted) return;
    tokens = list;
    if (chosen && !tokens.some(({ id }) => id === chosen)) choose("");
    else if (chosen) drawSide();
    drawTokens();
  }

  function drawTokens() {
    if (!tokens.length) return rows.replaceChildren(el("p", "dk-empty", t("pg_noTokens")));
    rows.replaceChildren(...tokens.map((token) => {
      const row = el("button", "dk-acc-row dk-acc-token" + (token.id === chosen ? " on" : ""), el("b", "dk-cut", token.label), el("span", "dk-cut", role(token.role)),
        state(token), el("span", "dk-cut", scope(token.allowed_instances)), el("span", "dk-cut", token.use_count ? time(token.last_used_at_ms) : t("pg_never")),
        el("span", "dk-cut", token.expires_at_ms ? time(token.expires_at_ms) : t("pg_forever")));
      row.type = "button";
      row.setAttribute("aria-current", String(token.id === chosen));
      row.onclick = () => choose(token.id);
      return row;
    }));
  }

  function choose(id: string) {
    chosen = id;
    if (secret?.id !== id) secret = undefined;
    frame.open("right");
    drawTokens();
    drawSide();
    if (!id) side.querySelector("input")?.focus();
  }

  function drawSide() {
    const token = tokens.find(({ id }) => id === chosen);
    side.replaceChildren(...(token ? details(token) : [form()]));
  }

  function form() {
    const name = input(), kind = select(ROLES.map((item) => [item, role(item)] as const), "operator"), about = el("p", "dk-srv-hint", t("pg_can_operator"));
    const hours = select(HOURS.map((n) => [String(n), n ? t(n === 24 ? "pg_day" : "pg_days", { n: n / 24 }) : t("pg_forever")] as const).concat([["own", t("pg_ownTime")]]), "720");
    const own = numeric(720, 1), ownLine = line("pg_hours", own), picked = new Set<string>();
    name.maxLength = 80;
    name.required = true;
    own.step = "1";
    const syncOwn = () => {
      const custom = hours.value === "own";
      ownLine.hidden = !custom;
      own.required = custom;
      if (!custom) own.setCustomValidity?.("");
    };
    syncOwn();
    name.oninput = () => name.setCustomValidity?.("");
    own.oninput = () => own.setCustomValidity?.("");
    kind.onchange = () => about.textContent = t("pg_can_" + kind.value);
    hours.onchange = syncOwn;
    const boxes = ctx.instances.map(({ id, name }) => {
      const box = input("", "checkbox");
      box.className = "dk-check";
      box.onchange = () => box.checked ? picked.add(id) : picked.delete(id);
      return el("label", "dk-acc-check", box, el("span", "dk-cut", name));
    });
    const submit = action(t("pg_createToken"), async () => {
      name.setCustomValidity?.("");
      own.setCustomValidity?.("");
      if (!node.reportValidity()) return;
      const label = name.value.trim();
      if (!label) {
        name.setCustomValidity?.(t("invalid"));
        node.reportValidity();
        name.focus();
        return;
      }
      let expires_in_hours: number | null;
      if (hours.value === "own") {
        const raw = own.value.trim();
        const parsed = raw ? Number(raw) : Number.NaN;
        const wanted = Math.round(parsed);
        if (!Number.isFinite(parsed) || parsed < 1 || !Number.isFinite(wanted) || wanted <= 0) {
          own.setCustomValidity?.(t("invalid"));
          node.reportValidity();
          own.focus();
          return;
        }
        expires_in_hours = wanted;
      } else {
        const wanted = Number(hours.value);
        if (!Number.isFinite(wanted) || wanted < 0) {
          hours.focus();
          return;
        }
        expires_in_hours = wanted > 0 ? wanted : null;
      }
      const { token, record } = await api.request<{ token: string; record: TokenSummary }>("access/tokens", {
        method: "POST", signal,
        body: { label, role: kind.value, allowed_instances: [...picked], expires_in_hours },
      });
      await reveal(token, record.id);
    }, "dk-btn primary");
    const node = el("form", "dk-acc-form", el("h2", "", t("pg_newToken")), line("pg_name", name), line("pg_role", kind), about, line("pg_expires", hours), ownLine,
      boxes.length > 0 && el("div", "dk-acc-scope", el("span", "", t("dk_servers")), el("div", "", ...boxes, el("p", "dk-srv-hint", t("pg_scopeHint")))), submit);
    node.onsubmit = (e) => {
      e.preventDefault();
      submit.click();
    };
    return node;
  }

  function details(token: TokenSummary) {
    const { id, label } = token, route = "access/tokens/" + encodeURIComponent(id);
    const change = (path: string, method: string, body?: object) => async () => {
      await api.request(path, { method, body, signal });
      toast(t("done"));
      await Promise.all([loadTokens(), refreshAudit()]);
    };
    const ask = (key: string, act: () => Promise<void>, danger = true) => async () => {
      if (await confirmModal(t(key, { name: label }), { danger, signal, confirmLabel: t(key.replace("Ask", "")) })) await act();
    };
    const rotate = async () => {
      const { token: value } = await api.request<{ token: string }>(route + "/rotate", { method: "POST", signal });
      await reveal(value, id);
    };
    return [
      el("div", "dk-acc-form", el("h2", "", label), secret?.id === id && secretBox(secret.value),
        fact("pg_role", role(token.role)), el("p", "dk-srv-hint", t("pg_can_" + token.role)), fact("srv_state", state(token)), fact("dk_servers", scope(token.allowed_instances)),
        fact("pg_expires", token.expires_at_ms ? time(token.expires_at_ms) : t("pg_forever")), fact("pg_created", `${time(token.created_at_ms)}, ${token.created_by}`),
        fact("pg_lastUsed", token.use_count ? [time(token.last_used_at_ms), token.last_used_ip].filter(Boolean).join(", ") : t("pg_never")),
        fact("pg_uses", token.use_count), fact("pg_begins", el("span", "mono", token.token_prefix))),
      el("div", "dk-acc-acts", action(t("pg_rotate"), ask("pg_rotateAsk", rotate, false), "dk-btn"),
        token.revoked ? action(t("pg_restore"), change(route, "PATCH", { revoked: false }), "dk-btn")
          : action(t("pg_revoke"), ask("pg_revokeAsk", change(route + "/revoke", "POST")), "dk-btn danger"),
        action(t("dk_delete"), ask("pg_removeAsk", change(route, "DELETE")), "dk-btn danger")),
    ];
  }

  // The server shows a token once, so it stays here until another one is chosen
  async function reveal(value: string, id: string) {
    secret = { value, id };
    chosen = id;
    await Promise.all([loadTokens(), refreshAudit()]);
  }

  function secretBox(value: string) {
    const link = `${location.origin}${location.pathname}?token=${encodeURIComponent(value)}`;
    return el("div", "dk-acc-secret", el("p", "", t("pg_once")), copyField("pg_token", value), copyField("pg_loginLink", link), el("p", "dk-srv-hint", t("pg_clientHint")));
  }

  function copyField(key: string, value: string) {
    const field = input(value);
    field.readOnly = true;
    field.setAttribute("aria-label", t(key));
    field.onfocus = () => field.select();
    return line(key, el("span", "dk-in dk-val", field, deskIcon("copy", t("copy"), () => run(() => copy(value)), 13)));
  }

  function auditLog() {
    const list = el("div", "dk-acc-rows"), query = input("", "search");
    const byRole = select([["", t("pg_allRoles")], ...ROLES.map((item) => [item, role(item)] as const)], "");
    const byServer = select([["", t("pg_allServers")], ...names], "");
    let timer = 0, asked = 0;
    query.placeholder = t("pg_findAudit");
    query.setAttribute("aria-label", query.placeholder);
    byRole.setAttribute("aria-label", t("pg_role"));
    byServer.setAttribute("aria-label", t("dk_server"));
    byRole.onchange = byServer.onchange = () => run(refreshAudit);
    query.oninput = () => {
      clearTimeout(timer);
      timer = window.setTimeout(() => run(refreshAudit), 200);
    };
    signal.addEventListener("abort", () => clearTimeout(timer), { once: true });
    refreshAudit = async () => {
      const turn = ++asked;
      const { entries = [] } = await api.request<{ entries: AuditEntry[] }>("access/audit", {
        query: { limit: 150, role: byRole.value || undefined, instance: byServer.value || undefined, action: query.value.trim() || undefined }, signal,
      });
      if (turn !== asked || signal.aborted) return;
      list.replaceChildren(...entries.map(entry));
      if (!entries.length) list.append(el("p", "dk-empty", t("pg_noAudit")));
    };
    run(refreshAudit);
    return el("section", "dk-srv-col", bar(t("pg_audit"), byRole, byServer, el("label", "dk-in", icon("search", 14), query), deskIcon("refresh", t("refresh"), () => run(refreshAudit), 14)),
      head("dk-acc-audit", "pg_time", "pg_result", "pg_who", "pg_what", "dk_server", "pg_address"), list);
  }

  function entry(item: AuditEntry) {
    const tone = item.status >= 400 ? item.status === 403 ? "amber" : "bad" : "ok";
    const row = el("div", "dk-acc-row dk-acc-audit", el("span", "", time(item.ts_ms)), el("span", tone, item.status),
      el("span", "dk-cut", el("b", "", item.actor_label), el("span", "dk-note", " " + role(item.role))), el("span", "dk-cut", item.action, el("span", "dk-note", " " + (item.detail || item.path.replace("/api/v1/", "")))),
      el("span", "dk-cut", item.instance_id ? names.get(item.instance_id) ?? item.instance_id : ""), el("span", "dk-cut", item.ip));
    row.title = [`${item.method} ${item.path}`, item.detail].filter(Boolean).join("\n");
    return row;
  }
}

function state({ status }: TokenSummary) {
  return el("span", status === "active" ? "ok" : status === "revoked" ? "bad" : "amber", t("pg_is_" + status));
}

function head(cls: string, ...keys: string[]) {
  return el("div", "dk-acc-row dk-acc-head " + cls, ...keys.map((key) => el("span", "dk-cut", t(key))));
}

function line(key: string, control: HTMLElement) {
  return el("label", "dk-fl", el("span", "dk-var-name", t(key)), control);
}

function fact(key: string, value: Node | string | number) {
  return el("div", "dk-fl", el("span", "dk-var-name", t(key)), el("span", "dk-acc-value", value));
}
