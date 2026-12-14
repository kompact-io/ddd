import { textPreview } from "./markdown.js";

export function chatRows(chats) {
  return chats.map((chat) => {
    let activity = chat.createdAt ?? 0;
    let last;
    // The transcript is ordered by the claimed message time. Use local
    // activity for the list order, so skewed sender clocks can't pin a row.
    for (const entry of chat.log) {
      if (entry.note) continue;
      last = entry;
      activity = Math.max(activity, entry.rx);
    }
    return { chat, activity, last, preview: last?.intro ? "Member introduction" : last ? textPreview(last.text) : "" };
  }).sort((a, b) => b.activity - a.activity || a.chat.name.localeCompare(b.chat.name));
}
