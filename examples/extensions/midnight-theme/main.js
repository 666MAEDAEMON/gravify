/// <reference path="../../../crates/gravify-ext/gravify.d.ts" />

export function activate() {
  gravify.themes.register({
    id: "midnight-slate",
    name: "Midnight Slate",
    tokens: {
      "bg.base": "#0b1018",
      "bg.elevated": "#131b28",
      "bg.highlight": "#1d293b",
      "text.primary": "#f1f5f9",
      "text.secondary": "#cbd5e1",
      "text.muted": "#a9b9ce",
      "accent.primary": "#22c55e",
      "accent.hover": "#16a34a",
      "border.subtle": "#243247",
      "radius.sm": 4,
      "radius.md": 8,
      "spacing.base": 8,
    },
  });
}

export function deactivate() {
  // Registrations are also cleaned up automatically by the host on unload/reload.
}
