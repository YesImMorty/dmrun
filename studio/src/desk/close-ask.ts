import { el, modal, t } from "../tools-host";

export type CloseAnswer = "save" | "drop" | "cancel";

export function askClose(name: string, note: string, save?: string): Promise<CloseAnswer> {
  return new Promise((resolve) => {
    const choice = (label: string, cls: string, answer: CloseAnswer) => {
      const button = el("button", cls, label);
      button.type = "button";
      button.onclick = () => {
        resolve(answer);
        dialog.close();
      };
      return button;
    };
    const keep = save && choice(save, "primary", "save");
    const drop = choice(t("dk_closeWithoutSaving"), "danger", "drop"), cancel = choice(t("cancel"), "", "cancel");
    const dialog = modal(t("dk_closeAsk", { name }), el("p", "muted", note), el("div", "row dk-close-ask", keep, drop, cancel));
    dialog.addEventListener("close", () => resolve("cancel"), { once: true });
    (keep || cancel).focus();
  });
}
