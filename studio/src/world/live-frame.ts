import { el } from "../tools-host";
import { buildLiveClientUrl, isEmbeddedInNativeApp, isUnreachableRemoteLoopback } from "./live-api";

/** The game in a frame. Moving the frame in the page would load it again, so every view keeps it where it put it */
export class LiveFrame {
  readonly notice = el("div", "wb-live-split-notice");
  readonly frame = el("iframe", "wb-live-iframe");
  readonly address = el("span", "wb-live-split-url mono", "");
  readonly tabLink: HTMLAnchorElement;
  loadedUrl = "";

  constructor(private signal: AbortSignal, private text: (key: "remoteLoopback" | "remoteLoopbackHelp", values?: Record<string, string>) => string) {
    this.tabLink = externalLink(el("a", "wb-icon-mini", "↗"));
    this.frame.name = "dmrun-live-preview";
    this.frame.setAttribute("allow", "fullscreen; pointer-lock");
    this.notice.hidden = true;
  }

  show(url: string): void {
    if (!url) return;
    this.address.textContent = url;
    const unreachable = isUnreachableRemoteLoopback(url);
    this.notice.hidden = !unreachable;
    this.frame.hidden = this.tabLink.hidden = unreachable;
    if (unreachable) {
      this.tabLink.removeAttribute("href");
      this.clear();
      this.notice.replaceChildren(
        el("strong", "", this.text("remoteLoopback", { url })),
        el("p", "muted", this.text("remoteLoopbackHelp")),
      );
      return;
    }
    const clientUrl = buildLiveClientUrl(url);
    this.tabLink.href = clientUrl;
    if (this.loadedUrl !== clientUrl) {
      this.loadedUrl = clientUrl;
      this.frame.src = clientUrl;
    }
  }

  clear(): void {
    this.loadedUrl = "";
    this.frame.src = "about:blank";
  }

  /** Set when the address makes the game join by itself, under this name */
  get joinsAs(): string {
    try {
      return new URL(this.loadedUrl).searchParams.get("player") ?? "";
    } catch {
      return "";
    }
  }

  reload(isShown: () => boolean): void {
    if (!this.loadedUrl) return;
    const url = this.loadedUrl;
    this.frame.src = "about:blank";
    requestAnimationFrame(() => {
      if (!this.signal.aborted && isShown()) this.frame.src = url;
    });
  }

  focus(isShown: () => boolean): void {
    if (!isShown()) return;
    requestAnimationFrame(() => {
      if (this.signal.aborted || !isShown()) return;
      try {
        this.frame.focus();
        this.frame.contentWindow?.focus();
      } catch {
        // Focus of a window from another origin may throw, focus of the frame is enough
      }
    });
  }
}

export function externalLink(link: HTMLAnchorElement): HTMLAnchorElement {
  link.target = "_blank";
  link.rel = "noopener noreferrer";
  link.onclick = (e) => {
    if (!isEmbeddedInNativeApp()) return;
    e.preventDefault();
    if (!link.href) return;
    const targetOrigin = window.location.origin && window.location.origin !== "null" ? window.location.origin : "*";
    window.parent.postMessage({ type: "dmrun:open-external-url", url: link.href }, targetOrigin);
  };
  return link;
}
