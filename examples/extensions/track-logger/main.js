/// <reference path="../../../crates/gravify-ext/gravify.d.ts" />

const HISTORY_KEY = "recent_tracks";
const MAX_HISTORY = 50;

export function activate(ctx) {
  gravify.log.info(`Activated ${ctx.extensionId}`);

  gravify.events.on("trackChange", (track) => {
    if (!track) return;

    const entry = {
      uri: track.uri,
      name: track.name,
      artists: track.artists,
      album: track.album,
      loggedAt: Date.now(),
    };

    const existing = gravify.storage.get(HISTORY_KEY);
    const history = Array.isArray(existing) ? existing : [];
    history.unshift(entry);
    if (history.length > MAX_HISTORY) {
      history.length = MAX_HISTORY;
    }

    gravify.storage.set(HISTORY_KEY, history);
    gravify.log.info(`Now playing: ${track.artists.join(", ")} - ${track.name}`);
  });

  gravify.commands.register({
    id: "show-last-logged",
    title: "Show last logged track",
    button: "player",
    shortcut: "Ctrl+Alt+Shift+L",
    run() {
      const history = gravify.storage.get(HISTORY_KEY);
      if (!Array.isArray(history) || history.length === 0) {
        gravify.toasts.show({ message: "No tracks logged yet.", level: "info" });
        return;
      }
      const last = history[0];
      gravify.toasts.show({
        message: `Last logged (${history.length} total): ${last.artists.join(", ")} - ${last.name}`,
        level: "info",
      });
    },
  });
}

export function deactivate() {
  gravify.log.info("Track Logger deactivated");
}
