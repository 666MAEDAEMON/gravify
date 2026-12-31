/// <reference path="../../../crates/gravify-ext/gravify.d.ts" />

let inspected = null;
let noteText = "";
let notes = [];

function buildPage() {
  const current = inspected || gravify.playback.getTrack();
  const headerChildren = [];

  if (current && current.imageId) {
    headerChildren.push({
      type: "image",
      spotifyId: current.imageId,
      alt: current.album || current.name,
      width: 96,
      height: 96,
    });
  }

  headerChildren.push({
    type: "column",
    gap: 4,
    children: [
      {
        type: "text",
        text: current ? current.name : "No track selected",
        style: "heading",
      },
      {
        type: "text",
        text: current
          ? `${(current.artists || []).join(", ")} — ${current.album || "Unknown album"}`
          : "Right-click any track and choose 'Inspect in Track Inspector'.",
        style: "muted",
      },
      {
        type: "text",
        text: current ? current.uri : "",
        style: "monospace",
      },
    ],
  });

  return {
    type: "column",
    gap: 12,
    children: [
      {
        type: "row",
        gap: 12,
        align: "center",
        children: headerChildren,
      },
      {
        type: "row",
        gap: 8,
        align: "end",
        children: [
          {
            type: "input",
            id: "note-input",
            label: "Quick note",
            placeholder: "Write a note for this track...",
            value: noteText,
          },
          {
            type: "button",
            id: "save-note",
            label: "Save Note",
            variant: "primary",
            disabled: !current,
          },
        ],
      },
      {
        type: "text",
        text: `Saved notes (${notes.length})`,
        style: "subheading",
      },
      {
        type: "list",
        items: notes.map((item, idx) => ({
          id: `note-${idx}`,
          title: item.text,
          subtitle: item.trackName,
          trailing: item.uri,
        })),
      },
    ],
  };
}

export function activate() {
  gravify.menus.register({
    id: "inspect-track",
    target: "track",
    when: "single",
    label: "Inspect in Track Inspector",
    run(context) {
      inspected = {
        uri: context.uri || "spotify:track:0000000000000000000000",
        id: context.id || "",
        name: context.name || "Unknown track",
        artists: [],
        album: "",
        imageId: null,
      };
      gravify.pages.setContent("inspector", buildPage());
      gravify.toasts.show({
        message: `Inspecting: ${inspected.name}`,
        level: "info",
      });
    },
  });

  gravify.pages.register({
    id: "inspector",
    title: "Track Inspector",
    icon: "info",
    render() {
      return buildPage();
    },
    onAction(action) {
      if (action.type === "inputChange" && action.id === "note-input") {
        noteText = action.value;
        return buildPage();
      }
      if (action.type === "buttonClick" && action.id === "save-note") {
        const current = inspected || gravify.playback.getTrack();
        if (current && noteText.trim().length > 0) {
          notes.unshift({
            trackName: current.name,
            uri: current.uri,
            text: noteText.trim(),
          });
          noteText = "";
          gravify.toasts.show({ message: "Note saved.", level: "success" });
        }
        return buildPage();
      }
      return buildPage();
    },
  });
}
