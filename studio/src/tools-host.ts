import type { WorkbenchScript } from "./load-tools";

// Scoped to the loading script. Nothing is stored on window.
export const host = document.currentScript as WorkbenchScript;
export const {
  action, api, area, badge, blankState, btn, buildAtelierImageUrl, copy, demoImage,
  el, field, form, grid, imports, input, modal, mono, muted, numeric, panel, poll,
  row, run, scoped, segment, select, stack, t, toast, toggle,
} = host.services;
