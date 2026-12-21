import type { WorkbenchScript } from "./load-tools";

// Scoped to the loading script. Nothing is stored on window.
export const host = document.currentScript as WorkbenchScript;
export const {
  action, addMessages, api, area, badge, btn, buildApiUrl, buildAtelierImageUrl, copy, disclosure,
  el, field, form, grid, HttpError, imports, input, modal, mono, muted, numeric, panel, poll,
  row, run, scoped, segment, select, stack, t, toast, toggle, withBridgeToken, withBrowse,
} = host.services;

export interface ConfirmModalOptions {
  title?: string;
  confirmLabel?: string;
  cancelLabel?: string;
  danger?: boolean;
  signal?: AbortSignal;
}

export function confirmModal(
  message: string,
  opts: ConfirmModalOptions = {},
): Promise<boolean> {
  if (opts.signal?.aborted) return Promise.resolve(false);
  return new Promise<boolean>((resolve) => {
    let settled = false;
    const finish = (value: boolean) => {
      if (settled) return;
      settled = true;
      resolve(value);
    };

    const cancelBtn = el("button", "", opts.cancelLabel || t("cancel"));
    cancelBtn.type = "button";
    cancelBtn.dataset.confirmCancel = "true";

    const okBtn = el(
      "button",
      opts.danger ? "danger" : "primary",
      opts.confirmLabel || t("confirm"),
    );
    okBtn.type = "button";
    okBtn.dataset.confirmOk = "true";

    const msgEl = el("p", "confirm-modal-msg", message);
    const actionsEl = el("div", "row confirm-modal-actions", cancelBtn, okBtn);

    const d = modal(opts.title || "confirm", msgEl, actionsEl);
    d.classList.add("confirm-modal");
    d.dataset.confirmModal = "true";

    const onAbort = () => {
      finish(false);
      if (d.open) d.close();
    };
    opts.signal?.addEventListener("abort", onAbort, { once: true });

    cancelBtn.onclick = () => {
      finish(false);
      d.close();
    };
    okBtn.onclick = () => {
      finish(true);
      d.close();
    };
    d.addEventListener("cancel", () => finish(false), { once: true });
    d.addEventListener("close", () => {
      opts.signal?.removeEventListener("abort", onAbort);
      finish(false);
    }, { once: true });

    (opts.danger ? cancelBtn : okBtn).focus();
  });
}
