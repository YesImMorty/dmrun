import {
  action, api, badge, btn, confirmModal, copy, el, field, grid, input, mono,
  muted, panel, row, run, select, stack, t, toast,
} from "../tools-host";
import type { Context } from "../context";
import type { AuditEntry, StudioRole, TokenSummary } from "../types";

const AC_COPY: Record<string, [string, string]> = {
  title: ["权限、多令牌与审计日志", "Access Tokens & Audit Log"],
  identity: ["当前登录身份", "Current Session Identity"],
  roleOwner: ["服主 (Owner)", "Owner"],
  roleOperator: ["运维 / 副服主 (Operator)", "Operator"],
  roleModerator: ["管理 / 巡查 (Moderator)", "Moderator"],
  roleDeveloper: ["开发 / 美工 (Developer)", "Developer"],
  roleViewer: ["只读观察 (Viewer)", "Viewer"],
  descOwner: ["全部权限：管理令牌与成员权限、增删实例、修改密钥与全套运维工具。", "Full control: issue/revoke tokens, create/delete instances, edit secrets & all tools."],
  descOperator: ["服务器运维：启停重启、Git/PR 部署、配置修改与备份回滚、回放管理、热更新、VV、审计查看。", "Server ops: lifecycle, Git/PR deploy, configs & backups, replays, hot-reload, VV, audit view."],
  descModerator: ["管理与巡查：查看状态与日志、在线玩家、只读 VV、回放查看/播放/书签/启停录制、事故抓包。", "Moderation: status, logs, live players, read-only VV, replays (no delete), incident capture."],
  descDeveloper: ["开发与资产：Atelier 工坊、开发者工具、热更新、性能分析、只读 VV 与回放查看。", "Dev & assets: Atelier, Developer tools, hot-reload, profiler, read-only VV & replay viewing."],
  descViewer: ["只读观察：查看授权实例状态、遥测、日志、在线玩家、事故与回放播放。", "Read-only: view allowed instances, telemetry, logs, online players, incidents & replays."],
  issueTitle: ["签发新访问令牌", "Issue New Access Token"],
  label: ["令牌名称 / 成员备注", "Token label / member"],
  labelPh: ["例如：副服主-小明 / 巡查组-回放", "e.g. Co-Host Alice / Mod Team"],
  role: ["角色权限", "Role"],
  expiry: ["有效期", "Expiration"],
  expNever: ["永不过期", "Never expires"],
  exp24h: ["24 小时", "24 hours"],
  exp7d: ["7 天", "7 days"],
  exp30d: ["30 天", "30 days"],
  exp90d: ["90 天", "90 days"],
  scope: ["实例访问范围（不勾选 = 全部实例）", "Instance scope (unchecked = all instances)"],
  allInstances: ["全部实例", "All instances"],
  issueBtn: ["生成令牌", "Generate Token"],
  secretTitle: ["新令牌已生成（仅展示这一次，请立即复制保存）", "Token Created (Shown Once — Copy Now)"],
  tokenSecret: ["访问令牌 (Token)", "Access Token"],
  directLogin: ["网页一键直登链接", "One-Click Web Login URL"],
  clientHint: ["客户端连接方式：客户端 → 服主台 → 连接远程 VPS 服主台 → 填入当前站点地址与上方令牌。", "Client setup: Launcher → Operator → Remote VPS Studio → enter this Studio URL + token above."],
  dismiss: ["我已保存", "Done"],
  tokensTitle: ["已签发令牌列表", "Issued Access Tokens"],
  emptyTokens: ["尚未签发子令牌。当前仅使用主服主令牌（root）。", "No scoped tokens issued yet. Only the master root token is active."],
  statusActive: ["有效", "Active"],
  statusRevoked: ["已吊销", "Revoked"],
  statusExpired: ["已过期", "Expired"],
  rotate: ["轮换密钥", "Rotate"],
  revoke: ["吊销", "Revoke"],
  restore: ["恢复启用", "Re-enable"],
  remove: ["删除", "Delete"],
  confirmRevoke: ["确定立即吊销令牌「{label}」吗？原持有人将立刻失去访问权限。", "Revoke token '{label}' immediately? Existing sessions using it will be blocked."],
  confirmRotate: ["确定轮换令牌「{label}」的密钥吗？旧令牌会立刻失效。", "Rotate secret for '{label}'? The previous token will stop working immediately."],
  confirmDelete: ["确定永久删除令牌记录「{label}」吗？", "Permanently delete token record '{label}'?"],
  usageInfo: ["使用 {n} 次 · 最近 IP: {ip} · 最近使用: {at}", "{n} uses · last IP: {ip} · last used: {at}"],
  neverUsed: ["尚未使用", "Never used"],
  expiresAt: ["到期: {at}", "Expires: {at}"],
  auditTitle: ["操作审计日志", "Audit Log"],
  auditEmpty: ["暂无符合条件的审计记录。", "No matching audit entries."],
  filterRole: ["按角色筛选", "Role"],
  filterInst: ["按实例筛选", "Instance"],
  filterQuery: ["搜索操作 / 人员 / 路径", "Search action / actor / path"],
  allRoles: ["全部角色", "All roles"],
  noAccess: ["当前角色无权查看令牌或审计日志。", "Your role does not have access to tokens or audit logs."],
  demoNote: ["演示模式下权限管理为本地模拟预览。", "Access control is read-only in demo mode."],
  copied: ["已复制到剪贴板", "Copied to clipboard"],
};

function ac(key: string, params?: Record<string, string | number>) {
  const pair = AC_COPY[key];
  if (!pair) return t(key, params);
  const zh = (document.documentElement.lang || "").toLowerCase().startsWith("zh");
  const raw = zh ? pair[0] : pair[1];
  return params
    ? raw.replace(/\{(\w+)\}/g, (m, k) => String(params[k] ?? m))
    : raw;
}

const ROLE_LIST: StudioRole[] = ["owner", "operator", "moderator", "developer", "viewer"];

export function roleLabel(role?: string) {
  switch (role) {
    case "owner": return ac("roleOwner");
    case "operator": return ac("roleOperator");
    case "moderator": return ac("roleModerator");
    case "developer": return ac("roleDeveloper");
    case "viewer": return ac("roleViewer");
    default: return role || "—";
  }
}

function roleDesc(role: string) {
  const key = "desc" + role.slice(0, 1).toUpperCase() + role.slice(1);
  return ac(key);
}

function roleBadgeTone(role: string) {
  if (role === "owner") return "ok";
  if (role === "operator") return "ok";
  if (role === "moderator" || role === "developer") return "amber";
  return "";
}

function fmtTime(ms?: number | null) {
  if (!ms) return "—";
  try {
    return new Date(ms).toLocaleString();
  } catch {
    return String(ms);
  }
}

export function access(ctx: Context) {
  const canManage = ctx.can("manage_access");
  const canAudit = ctx.can("view_audit");
  const root = stack();
  ctx.root.append(root);

  const p = ctx.info.principal;
  if (p) {
    const scopeText = p.allowed_instances?.length
      ? p.allowed_instances.join(", ")
      : ac("allInstances");
    root.append(
      panel(
        "",
        row(
          el("h2", "", ac("identity")),
          badge(roleLabel(p.role), roleBadgeTone(p.role)),
          mono(p.label + " (" + p.token_id + ")"),
        ),
        muted(roleDesc(p.role)),
        row(muted(ac("scope").split("（")[0] + ":"), mono(scopeText)),
      ),
    );
  }

  if (!canManage && !canAudit) {
    root.append(panel("", muted(ac("noAccess"))));
    return;
  }
  if (api.demo) {
    root.append(panel("", muted(ac("demoNote"))));
    return;
  }

  // One-time secret reveal card (populated after creating or rotating a token)
  const revealWrap = el("div", "access-reveal-wrap");
  revealWrap.hidden = true;
  root.append(revealWrap);

  function showSecret(secret: string, record: TokenSummary) {
    const base = location.origin + location.pathname;
    const loginUrl = `${base}?token=${encodeURIComponent(secret)}`;
    const tokIn = input(secret);
    tokIn.readOnly = true;
    const urlIn = input(loginUrl);
    urlIn.readOnly = true;
    revealWrap.hidden = false;
    revealWrap.replaceChildren(
      el(
        "section",
        "panel access-secret-card",
        row(
          el("strong", "", ac("secretTitle")),
          badge(roleLabel(record.role), roleBadgeTone(record.role)),
          mono(record.label),
        ),
        field(ac("tokenSecret"), row(tokIn, action(t("copy"), () => { copy(secret); toast(ac("copied")); }, "primary"))),
        field(ac("directLogin"), row(urlIn, action(t("copy"), () => { copy(loginUrl); toast(ac("copied")); }))),
        muted(ac("clientHint")),
        row(action(ac("dismiss"), () => { revealWrap.hidden = true; revealWrap.replaceChildren(); })),
      ),
    );
    revealWrap.scrollIntoView({ behavior: "smooth", block: "nearest" });
  }

  // --- Token Management (Owner only) ---
  if (canManage) {
    const labelIn = input();
    labelIn.placeholder = ac("labelPh");
    labelIn.maxLength = 80;
    const roleSel = select(ROLE_LIST.map((r) => [r, roleLabel(r)] as const), "operator");
    const roleHint = muted(roleDesc(roleSel.value));
    roleSel.onchange = () => { roleHint.textContent = roleDesc(roleSel.value); };
    const expSel = select(
      [
        ["0", ac("expNever")],
        ["24", ac("exp24h")],
        ["168", ac("exp7d")],
        ["720", ac("exp30d")],
        ["2160", ac("exp90d")],
      ],
      "720",
    );

    const selectedScope = new Set<string>();
    const scopeBox = row();
    for (const inst of ctx.instances) {
      const chk = input("", "checkbox");
      chk.onchange = () => {
        if (chk.checked) selectedScope.add(inst.id);
        else selectedScope.delete(inst.id);
      };
      scopeBox.append(el("label", "check", chk, `${inst.name} (${inst.id})`));
    }
    if (!ctx.instances.length) {
      scopeBox.append(muted(ac("allInstances")));
    }

    const tokenList = stack();
    const issueBtn = action(ac("issueBtn"), async () => {
      const label = labelIn.value.trim();
      if (!label) {
        labelIn.focus();
        return;
      }
      const hours = Number(expSel.value) || 0;
      const res = await api.request<{ token: string; record: TokenSummary }>("access/tokens", {
        method: "POST",
        body: {
          label,
          role: roleSel.value,
          allowed_instances: [...selectedScope],
          expires_in_hours: hours > 0 ? hours : null,
        },
        signal: ctx.signal,
      });
      labelIn.value = "";
      showSecret(res.token, res.record);
      toast(t("done"));
      await loadTokens();
      if (canAudit) await loadAudit();
    }, "primary");

    root.append(
      el(
        "div",
        "access-grid",
        panel(
          "",
          el("h3", "", ac("issueTitle")),
          grid(
            el("label", "field", el("span", "", ac("label")), labelIn),
            el("label", "field", el("span", "", ac("role")), roleSel),
            el("label", "field", el("span", "", ac("expiry")), expSel),
          ),
          roleHint,
          el("div", "field", el("span", "", ac("scope")), scopeBox),
          row(issueBtn),
        ),
        panel(
          "",
          el("div", "row panel-head", el("h3", "", ac("tokensTitle")), btn("refresh", loadTokens, "text-btn")),
          tokenList,
        ),
      ),
    );

    async function loadTokens() {
      const res = await api.request<{ tokens: TokenSummary[] }>("access/tokens", {
        signal: ctx.signal,
      });
      if (ctx.signal.aborted) return;
      const items = res.tokens ?? [];
      if (!items.length) {
        tokenList.replaceChildren(muted(ac("emptyTokens")));
        return;
      }
      tokenList.replaceChildren(
        ...items.map((tok) => {
          const stKey = tok.status === "active"
            ? "statusActive"
            : tok.status === "revoked"
            ? "statusRevoked"
            : "statusExpired";
          const stTone = tok.status === "active" ? "ok" : tok.status === "revoked" ? "bad" : "amber";
          const scopeStr = tok.allowed_instances.length
            ? tok.allowed_instances.join(", ")
            : ac("allInstances");
          const usageStr = tok.use_count > 0
            ? ac("usageInfo", {
              n: tok.use_count,
              ip: tok.last_used_ip || "—",
              at: fmtTime(tok.last_used_at_ms),
            })
            : ac("neverUsed");
          const expStr = tok.expires_at_ms ? ac("expiresAt", { at: fmtTime(tok.expires_at_ms) }) : ac("expNever");

          const rotateB = action(ac("rotate"), async () => {
            if (!await confirmModal(ac("confirmRotate", { label: tok.label }), { signal: ctx.signal })) return;
            const r = await api.request<{ token: string; record: TokenSummary }>(
              "access/tokens/" + encodeURIComponent(tok.id) + "/rotate",
              { method: "POST", signal: ctx.signal },
            );
            showSecret(r.token, r.record);
            toast(t("done"));
            await loadTokens();
            if (canAudit) await loadAudit();
          });

          const toggleRevokeB = tok.revoked
            ? action(ac("restore"), async () => {
              await api.request("access/tokens/" + encodeURIComponent(tok.id), {
                method: "PATCH",
                body: { revoked: false },
                signal: ctx.signal,
              });
              toast(t("done"));
              await loadTokens();
              if (canAudit) await loadAudit();
            })
            : action(ac("revoke"), async () => {
              if (!await confirmModal(ac("confirmRevoke", { label: tok.label }), { danger: true, signal: ctx.signal })) return;
              await api.request("access/tokens/" + encodeURIComponent(tok.id) + "/revoke", {
                method: "POST",
                signal: ctx.signal,
              });
              toast(t("done"));
              await loadTokens();
              if (canAudit) await loadAudit();
            }, "danger");

          const deleteB = action(ac("remove"), async () => {
            if (!await confirmModal(ac("confirmDelete", { label: tok.label }), { danger: true, signal: ctx.signal })) return;
            await api.request("access/tokens/" + encodeURIComponent(tok.id), {
              method: "DELETE",
              signal: ctx.signal,
            });
            toast(t("done"));
            await loadTokens();
            if (canAudit) await loadAudit();
          }, "text-btn");

          return el(
            "div",
            "record access-token-row",
            row(
              el("strong", "", tok.label),
              badge(roleLabel(tok.role), roleBadgeTone(tok.role)),
              badge(ac(stKey), stTone),
              mono(tok.token_prefix),
              mono(scopeStr),
            ),
            muted(`${usageStr} · ${expStr}`),
            row(rotateB, toggleRevokeB, deleteB),
          );
        }),
      );
    }

    run(loadTokens);
  }

  // --- Audit Log Viewer (Owner + Operator) ---
  const auditList = el("div", "stack audit-scroll");
  const fRole = select([["", ac("allRoles")], ...ROLE_LIST.map((r) => [r, roleLabel(r)] as const)], "");
  const fInst = select([["", ac("allInstances")], ...ctx.instances.map((i) => [i.id, i.name] as const)], "");
  const fQuery = input("", "search");
  fQuery.placeholder = ac("filterQuery");

  async function loadAudit() {
    if (!canAudit) return;
    const res = await api.request<{ entries: AuditEntry[] }>("access/audit", {
      query: {
        limit: 150,
        role: fRole.value || undefined,
        instance: fInst.value || undefined,
        action: fQuery.value.trim() || undefined,
      },
      signal: ctx.signal,
    });
    if (ctx.signal.aborted) return;
    const rows = res.entries ?? [];
    if (!rows.length) {
      auditList.replaceChildren(muted(ac("auditEmpty")));
      return;
    }
    auditList.replaceChildren(
      ...rows.map((e) => {
        const tone = e.status >= 500 ? "bad" : e.status === 403 ? "amber" : e.status >= 400 ? "bad" : "ok";
        return el(
          "div",
          "audit-row",
          row(
            mono(fmtTime(e.ts_ms)),
            badge(String(e.status), tone),
            badge(roleLabel(e.role), roleBadgeTone(e.role)),
            el("strong", "", e.actor_label),
            mono(e.ip),
            mono(`${e.method} ${e.action}`),
            e.instance_id && badge(e.instance_id),
          ),
          muted(e.path + (e.detail ? ` — ${e.detail}` : "")),
        );
      }),
    );
  }

  if (canAudit) {
    fRole.onchange = () => run(loadAudit);
    fInst.onchange = () => run(loadAudit);
    fQuery.onkeydown = (e) => { if (e.key === "Enter") run(loadAudit); };
    root.append(
      panel(
        "",
        el("div", "row panel-head", el("h3", "", ac("auditTitle")), btn("refresh", loadAudit, "text-btn")),
        el(
          "div",
          "form-grid-3",
          el("label", "field", el("span", "", ac("filterRole")), fRole),
          el("label", "field", el("span", "", ac("filterInst")), fInst),
          el("label", "field", el("span", "", ac("filterQuery")), fQuery),
        ),
        auditList,
      ),
    );
    run(loadAudit);
  }
}
