import {
  addMessages, api, area, btn, confirmModal, el, field, input, modal, muted, panel, row, run, segment, select, stack, t, toast,
} from "../tools-host";
import type { Context } from "../context";
import type { ConfigFile, Instance } from "../types";
import { computeLineDiff } from "../pixel-core";
import { standardConfigs } from "../samples";

addMessages(`cfg_newFile|新建文件|New file|新增檔案|新しいファイル|새 파일|Новый файл|Archivo nuevo
cfg_newFolder|新建文件夹|New folder|新增資料夾|新しいフォルダー|새 폴더|Новая папка|Carpeta nueva
cfg_upload|上传|Upload|上傳|アップロード|업로드|Загрузить|Subir
cfg_download|下载|Download|下載|ダウンロード|다운로드|Скачать|Descargar
cfg_delete|删除|Delete|刪除|削除|삭제|Удалить|Eliminar
cfg_path|路径|Path|路徑|パス|경로|Путь|Ruta
cfg_create|创建|Create|建立|作成|만들기|Создать|Crear
cfg_deleteAsk|删除 {name}？备份中会保留一份副本。|Delete {name}? A copy stays in the backups.|刪除 {name}？備份中會保留一份副本。|{name} を削除しますか？コピーはバックアップに残ります。|{name}을(를) 삭제할까요? 사본은 백업에 남습니다.|Удалить {name}? Копия останется в резервных копиях.|¿Eliminar {name}? Queda una copia en las copias de seguridad.
cfg_folderAsk|删除文件夹 {name}？|Delete the folder {name}?|刪除資料夾 {name}？|フォルダー {name} を削除しますか？|{name} 폴더를 삭제할까요?|Удалить папку {name}?|¿Eliminar la carpeta {name}?
cfg_replaceAsk|已存在：{names}。要替换吗？|Already there: {names}. Replace?|已存在：{names}。要取代嗎？|既に存在します: {names}。置き換えますか？|이미 있음: {names}. 바꿀까요?|Уже есть: {names}. Заменить?|Ya existe: {names}. ¿Reemplazar?
cfg_replace|替换|Replace|取代|置き換え|바꾸기|Заменить|Reemplazar
cfg_exists|{name} 已存在|{name} already exists|{name} 已存在|{name} は既に存在します|{name}이(가) 이미 있습니다|{name} уже есть|{name} ya existe
cfg_binary|此文件不能作为文本编辑|This file cannot be edited as text|此檔案無法作為文字編輯|このファイルはテキストとして編集できません|이 파일은 텍스트로 편집할 수 없습니다|Этот файл нельзя править как текст|Este archivo no se puede editar como texto
cfg_folderEmpty|文件夹为空|The folder is empty|資料夾是空的|フォルダーは空です|폴더가 비어 있습니다|Папка пуста|La carpeta está vacía
cfg_folderFull|只能删除空文件夹|Only an empty folder can be deleted|只能刪除空資料夾|空のフォルダーだけ削除できます|빈 폴더만 삭제할 수 있습니다|Удалить можно только пустую папку|Solo se puede eliminar una carpeta vacía
cfg_linkOwner|config 是指向 {path} 的链接。允许后 Studio 才会打开它。|config is a link to {path}. Studio opens it only after you allow it.|config 是指向 {path} 的連結。允許後 Studio 才會開啟它。|config は {path} へのリンクです。許可すると Studio で開けます。|config는 {path}(으)로 연결된 링크입니다. 허용해야 Studio에서 열립니다.|config - это ссылка на {path}. Studio откроет её, только если вы разрешите.|config es un enlace a {path}. Studio lo abre solo si lo permites.
cfg_linkOther|config 是指向服务器目录之外的链接。需要所有者在此处允许。|config is a link to a folder outside the server. An owner has to allow it here.|config 是指向伺服器目錄之外的連結。需要擁有者在此處允許。|config はサーバー外のフォルダーへのリンクです。所有者がここで許可する必要があります。|config는 서버 밖의 폴더로 연결된 링크입니다. 소유자가 여기에서 허용해야 합니다.|config - это ссылка на папку вне сервера. Её должен разрешить здесь владелец.|config es un enlace a una carpeta fuera del servidor. Un propietario debe permitirlo aquí.
cfg_tooLarge|{name} 超过 16 MiB 上传限制|{name} exceeds the 16 MiB upload limit|{name} 超過 16 MiB 上傳限制|{name} は 16 MiB のアップロード上限を超えています|{name}이(가) 16 MiB 업로드 제한을 초과합니다|{name} превышает лимит загрузки 16 МиБ|{name} supera el límite de subida de 16 MiB
cfg_allow|允许此文件夹|Allow this folder|允許此資料夾|このフォルダーを許可|이 폴더 허용|Разрешить эту папку|Permitir esta carpeta`);

export const MAX_CONFIG_UPLOAD_BYTES = 16 * 1024 * 1024;

export interface ConfigName {
  path: string;
  exists?: boolean;
  writable?: boolean;
  size_bytes?: number;
}

export interface ConfigTree {
  files: ConfigName[];
  folders: string[];
  undeclared_link?: string;
}

export function configPanel(ctx: Context, path: string, signal: AbortSignal) {
  const drafts = new Map<string, string>(), body = stack(), root = panel("files", body);
  let open = "";
  const draw = async (next?: string) => {
    const tree = await configTree(path, signal), folders = tree.folders.map((folder) => folder + "/");
    if (signal.aborted) return;
    const names = [...configNames(tree), ...folders].sort((a, b) => Number(b === "dmrun.json") - Number(a === "dmrun.json") || a.localeCompare(b));
    open = [next, open, "config/config.txt"].find((name) => name && names.includes(name)) ?? names[0];
    const picker = select(names.map((name) => [name, name]), open), tools = row(), view = stack();
    const act = configActions(path, signal, tree, drafts, draw), { body: form, load } = configEditor(ctx, path, tree.files, signal, drafts);
    const show = async () => {
      open = picker.value;
      const file = tree.files.find((item) => item.path === open), folder = open.replace(/\/?[^/]*$/, "") || "config";
      const edit = ctx.can("edit_configs") && tree.undeclared_link === undefined;
      tools.replaceChildren(...[
        edit && btn("cfg_newFile", () => act.newFile(folder)),
        edit && btn("cfg_newFolder", () => act.newFolder(folder)),
        edit && btn("cfg_upload", () => act.upload(folder)),
        file?.exists && btn("cfg_download", () => act.download(open)),
        edit && (open.endsWith("/") ? isEmpty(tree, folder) : removable(file, ctx.can("manage_access"))) &&
          btn("cfg_delete", () => open.endsWith("/") ? act.removeFolder(folder) : act.remove(open), "danger"),
      ].filter((item) => item instanceof HTMLElement));
      if (open.endsWith("/")) view.replaceChildren(muted(t(isEmpty(tree, folder) ? "cfg_folderEmpty" : "cfg_folderFull")));
      else {
        view.replaceChildren(form);
        await load(open);
      }
    };
    picker.onchange = () => run(show);
    const notice = linkNotice(ctx, path, tree, signal, draw);
    body.replaceChildren(...notice ? [notice] : [], field("file", picker), tools, view);
    await show();
  };
  run(() => draw());
  return root;
}

export async function configTree(path: string, signal: AbortSignal): Promise<ConfigTree> {
  const tree = await api.request<Partial<ConfigTree>>(path + "/configs", { signal });
  return { ...tree, files: tree.files ?? [], folders: tree.folders ?? [] };
}

/** While `config` is a link nobody allowed, its files are unreadable rather than missing */
export function configNames({ files, undeclared_link }: ConfigTree) {
  const names = [...new Set([...standardConfigs, ...files.map((file) => file.path)])];
  return undeclared_link === undefined ? names : names.filter((name) => !name.startsWith("config/"));
}

export const isEmpty = ({ files, folders }: ConfigTree, folder: string) =>
  !files.some((file) => file.exists !== false && file.path.startsWith(folder + "/")) && !folders.some((item) => item.startsWith(folder + "/"));

export const removable = (file?: ConfigName, canDeleteSensitive = true) =>
  !!file && file.exists !== false && file.writable !== false && file.path !== "dmrun.json" &&
  (canDeleteSensitive || !file.path.toLowerCase().includes("dbconfig"));

export function linkNotice(ctx: Context, path: string, tree: ConfigTree, signal: AbortSignal, changed: () => unknown) {
  const target = tree.undeclared_link;
  if (target === undefined) return;
  if (!target || !ctx.can("manage_instances")) return el("p", "muted", t("cfg_linkOther"));
  return stack(el("p", "", t("cfg_linkOwner", { path: target })), row(btn("cfg_allow", async () => {
    const { external_storage } = await api.request<Instance>(path, { signal, wrap: "instance" });
    await api.request(path, { method: "PATCH", body: { external_storage: { ...external_storage, config: target } }, signal });
    await changed();
  }, "primary")));
}

export function configActions(
  path: string, signal: AbortSignal, tree: ConfigTree, drafts: Map<string, string>, changed: (open?: string) => unknown,
) {
  const exists = (name: string) => tree.files.some((file) => file.path === name && file.exists !== false);
  return { newFile, newFolder, upload, download, remove, removeFolder };

  function newFile(folder: string) {
    askPath("cfg_newFile", folder, async (name) => {
      if (exists(name)) throw Error(t("cfg_exists", { name }));
      await api.request(path + "/configs/file", {
        method: "PUT", body: { path: name, raw: name.endsWith(".json") ? "{}\n" : "", create: true }, signal,
      });
      await changed(name);
    });
  }

  function newFolder(folder: string) {
    askPath("cfg_newFolder", folder, async (name) => {
      await api.request(path + "/configs/folder", { method: "POST", query: { path: name }, signal });
      await changed(name + "/");
    });
  }

  function upload(folder: string) {
    const picker = input("", "file");
    picker.multiple = true;
    picker.onchange = () => run(async () => {
      const files = [...picker.files ?? []];
      const oversize = files.find((file) => file.size > MAX_CONFIG_UPLOAD_BYTES);
      if (oversize) throw Error(t("cfg_tooLarge", { name: oversize.name }));
      const taken = files.filter((file) => exists(folder + "/" + file.name));
      const names = taken.map((file) => file.name).join(", ");
      if (taken.length && !await confirmModal(t("cfg_replaceAsk", { names }), { confirmLabel: t("cfg_replace"), danger: true, signal })) return;
      let last: string | undefined;
      try {
        for (const file of files) {
          const name = folder + "/" + file.name;
          await api.request(path + "/configs/upload", {
            method: "PUT", query: { path: name, replace: taken.includes(file) ? 1 : undefined }, upload: file, signal,
          });
          drafts.delete(name);
          last = name;
        }
        toast(t("done"));
      } finally {
        if (last) await changed(last);
      }
    });
    picker.click();
  }

  async function download(name: string) {
    const blob = await api.request<Blob>(path + "/configs/download", { query: { path: name }, download: true, signal });
    const link = el("a"), url = URL.createObjectURL(blob);
    link.href = url;
    link.download = name.split("/").pop()!;
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }

  async function remove(name: string) {
    if (!await confirmModal(t("cfg_deleteAsk", { name }), { confirmLabel: t("cfg_delete"), danger: true, signal })) return;
    await api.request(path + "/configs/file", { method: "DELETE", query: { path: name }, signal });
    drafts.delete(name);
    await changed();
  }

  async function removeFolder(name: string) {
    if (!await confirmModal(t("cfg_folderAsk", { name }), { confirmLabel: t("cfg_delete"), danger: true, signal })) return;
    await api.request(path + "/configs/folder", { method: "DELETE", query: { path: name }, signal });
    await changed();
  }
}

function askPath(title: string, folder: string, create: (name: string) => Promise<void>) {
  const name = input(folder + "/"), submit = btn("cfg_create", async () => {
    await create(name.value.trim().replace(/\/+$/, ""));
    dialog.close();
  }, "primary");
  name.onkeydown = (e) => {
    if (e.key !== "Enter" || e.isComposing) return;
    e.preventDefault();
    submit.click();
  };
  const dialog = modal(title, field("cfg_path", name), row(submit));
  name.focus();
  name.setSelectionRange(name.value.length, name.value.length);
}

export function configEditor(ctx: Context, path: string, files: ConfigName[], signal: AbortSignal, drafts = new Map<string, string>(), saved = () => {}) {
  const body = stack();
  let seq = 0;
  async function load(file: string) {
    const n = ++seq;
    body.replaceChildren(muted(t("loading")));
    const known = files.find((f) => f.path === file);
    const canEdit = ctx.can("edit_configs") && known?.writable !== false;
    const source = (!known || known.exists === false)
      ? { raw: "", entries: [], format: file.endsWith(".json") ? "json" : "ss13_txt" }
      : await api.request<ConfigFile>(path + "/configs/file", {
        query: { path: file },
        wrap: "file",
        signal,
      });
    if (n !== seq || signal.aborted) return;
    if (source.format === "binary") {
      body.replaceChildren(el("p", "muted", t("cfg_binary")));
      return;
    }
    const draft = () => canEdit ? (drafts.get(file) ?? source.raw) : source.raw;
    const edit = (next: string) => {
      if (!canEdit) return;
      next === source.raw ? drafts.delete(file) : drafts.set(file, next);
    };
    let mode = source.format === "text" ? "raw" : "visual";
    const editor = stack(), tabs = el("div"), filterIn = input("", "search");
    filterIn.placeholder = t("search") + "…";
    filterIn.style.maxWidth = "260px";

    function applyFilter() {
      const q = filterIn.value.trim().toLowerCase();
      for (const child of editor.children) {
        if (!(child instanceof HTMLElement)) continue;
        const txt = (child.dataset.cfgKey || child.textContent || "").toLowerCase();
        child.hidden = Boolean(q) && !txt.includes(q);
      }
    }
    filterIn.oninput = applyFilter;

    function draw(key: string) {
      mode = key;
      if (source.format !== "text") tabs.replaceChildren(segment(["visual", "raw"], mode, draw));
      filterIn.hidden = mode === "raw";
      editor.replaceChildren();
      if (mode === "raw") {
        const raw = area(draft());
        raw.setAttribute("aria-label", t("raw"));
        raw.style.minHeight = "260px";
        raw.readOnly = !canEdit;
        if (canEdit) {
          raw.oninput = () => {
            edit(raw.value);
          };
        }
        editor.append(raw);
        return;
      }
      if (source.format === "json") {
        let record: Record<string, unknown>;
        try {
          record = JSON.parse(draft() || "{}");
          if (!record || typeof record !== "object" || Array.isArray(record)) throw Error();
        } catch {
          draw("raw");
          return;
        }
        for (const [k, v] of Object.entries(record)) {
          const control = input(typeof v === "string" ? v : JSON.stringify(v));
          control.readOnly = !canEdit;
          if (canEdit) {
            control.oninput = () => {
              try {
                record[k] = typeof v === "string" ? control.value : JSON.parse(control.value);
                control.setCustomValidity("");
                edit(JSON.stringify(record, null, 2) + "\n");
              } catch {
                control.setCustomValidity(t("invalid"));
              }
            };
          }
          const rowField = field(k, control);
          rowField.dataset.cfgKey = k;
          editor.append(rowField);
        }
        if (!Object.keys(record).length) draw("raw");
        else applyFilter();
      } else {
        const lines = draft().split("\n");
        for (let idx = 0; idx < lines.length; idx++) {
          const match = /^(\s*)([^#\s]\S*)(\s*)(.*)$/.exec(lines[idx]);
          if (!match) continue;
          const control = input(match[4]);
          control.readOnly = !canEdit;
          if (canEdit) {
            control.oninput = () => {
              lines[idx] = match[1] + match[2] +
                (control.value ? (match[3] || " ") + control.value : "");
              edit(lines.join("\n"));
            };
          }
          const rowField = field(match[2], control);
          rowField.dataset.cfgKey = match[2] + " " + match[4];
          editor.append(rowField);
        }
        if (!editor.children.length) draw("raw");
        else applyFilter();
      }
    }

    body.replaceChildren(
      row(tabs, filterIn),
      editor,
      ...(canEdit
        ? [btn("previewDiff", () => {
          for (const control of editor.querySelectorAll("input")) {
            if (!control.reportValidity()) return;
          }
          const diff = computeLineDiff(source.raw, draft());
          const pre = el(
            "pre",
            "diff",
            ...diff.map((l) =>
              el(
                "div",
                l.kind,
                (l.kind === "add" ? "+" : l.kind === "remove" ? "-" : " ") + " " + l.text,
              )
            ),
          );
          const d = modal(
            "previewDiff",
            pre,
            muted(t("backupHint")),
            btn("save", async () => {
              const result = await api.request<{ backup_path?: string }>(path + "/configs/file", {
                method: "PUT",
                body: { path: file, raw: draft() },
                wrap: "result",
                signal,
              });
              d.close();
              toast(result.backup_path ? t("backup", { path: result.backup_path }) : t("saved"));
              if (!known) files.push({ path: file, exists: true });
              else known.exists = true;
              drafts.delete(file);
              saved();
              await load(file);
            }, "primary"),
          );
        }, "primary")]
        : []),
    );
    draw(mode);
  }
  return { body, load };
}
