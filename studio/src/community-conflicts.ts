export const COMMUNITY_CONFLICT_ENV_KEYS = [
  "DMRUN_SERVER_NAME",
  "DMRUN_SERVER_TAGLINE",
  "DMRUN_SERVER_DESC",
  "DMRUN_SERVER_CODEBASE",
  "DMRUN_SERVER_TAGS",
  "DMRUN_SERVER_REGION",
] as const;

export type CommunityConflictEnvKey = typeof COMMUNITY_CONFLICT_ENV_KEYS[number];

export interface CommunityFormFields {
  server_name?: string;
  server_desc?: string;
  server_codebase?: string;
  server_region?: string;
  server_tags?: readonly string[];
}

export type CommunityConflict =
  | {
      kind: "cliServerName";
      value: string;
    }
  | {
      kind: "env";
      key: CommunityConflictEnvKey;
      value: string;
      /** "shadowed" when the corresponding form field is non-empty; "active" when the form field is empty. */
      effect: "active" | "shadowed";
      field: keyof CommunityFormFields;
    };

export interface ResolvedCommunityConflicts {
  extraArgs: string[];
  extraEnv: Record<string, string>;
  server_codebase?: string;
}

const ENV_TO_FIELD: Record<CommunityConflictEnvKey, keyof CommunityFormFields> = {
  DMRUN_SERVER_NAME: "server_name",
  DMRUN_SERVER_TAGLINE: "server_desc",
  DMRUN_SERVER_DESC: "server_desc",
  DMRUN_SERVER_CODEBASE: "server_codebase",
  DMRUN_SERVER_TAGS: "server_tags",
  DMRUN_SERVER_REGION: "server_region",
};

const CONFLICT_ENV_SET = new Set<string>(COMMUNITY_CONFLICT_ENV_KEYS);

function hasFieldValue(community: CommunityFormFields, field: keyof CommunityFormFields): boolean {
  if (field === "server_tags") {
    return Array.isArray(community.server_tags) && community.server_tags.some((tag) => String(tag).trim().length > 0);
  }
  return String(community[field] ?? "").trim().length > 0;
}

function findCliServerName(extraArgs: readonly string[]): { present: boolean; value: string } {
  let present = false;
  let value = "";
  for (let i = 0; i < extraArgs.length; i++) {
    const arg = String(extraArgs[i] ?? "").trim();
    if (arg === "--server-name") {
      present = true;
      const next = extraArgs[i + 1];
      if (next !== undefined && !String(next).trim().startsWith("--")) {
        value = String(next).trim();
        i++;
      } else {
        value = "";
      }
    } else if (arg.startsWith("--server-name=")) {
      present = true;
      value = arg.slice("--server-name=".length).trim();
    }
  }
  return { present, value };
}

export function detectCommunityConflicts(
  extraArgs: readonly string[],
  extraEnv: Record<string, string>,
  community: CommunityFormFields,
): CommunityConflict[] {
  const conflicts: CommunityConflict[] = [];
  const cli = findCliServerName(extraArgs);
  if (cli.present) {
    conflicts.push({ kind: "cliServerName", value: cli.value });
  }
  const normalizedEnv = new Map<string, string>();
  for (const [rawKey, rawVal] of Object.entries(extraEnv ?? {})) {
    const key = rawKey.trim();
    if (key) normalizedEnv.set(key, String(rawVal ?? "").trim());
  }
  for (const key of COMMUNITY_CONFLICT_ENV_KEYS) {
    if (!normalizedEnv.has(key)) continue;
    const field = ENV_TO_FIELD[key];
    conflicts.push({
      kind: "env",
      key,
      value: normalizedEnv.get(key) ?? "",
      effect: hasFieldValue(community, field) ? "shadowed" : "active",
      field,
    });
  }
  return conflicts;
}

export function resolveCommunityConflicts(
  extraArgs: readonly string[],
  extraEnv: Record<string, string>,
  community: CommunityFormFields,
): ResolvedCommunityConflicts {
  const cleanedArgs: string[] = [];
  for (let i = 0; i < extraArgs.length; i++) {
    const raw = String(extraArgs[i] ?? "");
    const trimmed = raw.trim();
    if (trimmed === "--server-name") {
      const next = extraArgs[i + 1];
      if (next !== undefined && !String(next).trim().startsWith("--")) {
        i++;
      }
      continue;
    }
    if (trimmed.startsWith("--server-name=")) {
      continue;
    }
    cleanedArgs.push(raw);
  }

  let promotedCodebase: string | undefined;
  const cleanedEnv: Record<string, string> = {};
  for (const [rawKey, rawVal] of Object.entries(extraEnv ?? {})) {
    const key = rawKey.trim();
    if (key === "DMRUN_SERVER_CODEBASE") {
      const val = String(rawVal ?? "").trim();
      if (!String(community.server_codebase ?? "").trim() && val) {
        promotedCodebase = val;
      }
      continue;
    }
    if (CONFLICT_ENV_SET.has(key)) {
      continue;
    }
    cleanedEnv[rawKey] = rawVal;
  }

  const out: ResolvedCommunityConflicts = {
    extraArgs: cleanedArgs,
    extraEnv: cleanedEnv,
  };
  if (promotedCodebase !== undefined) {
    out.server_codebase = promotedCodebase;
  }
  return out;
}
