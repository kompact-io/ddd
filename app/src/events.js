export const EVENT_LIMIT = 150;

// No labels, URLs, keys, links, message content, or raw exceptions.
export const eventLabels = Object.freeze({
  started: "Chat started on this device",
  joined: "Invite accepted",
  added: "Member accepted in an existing chat",
  rejected: "Link or member data rejected",
  camera: "QR camera unavailable",
  copied: "Link or verifying ID copied",
  clipboard: "Clipboard unavailable; manual copy offered",
  published: "Message published to server",
  shared: "Invite or reply link published",
  sendFailed: "Message publish failed",
  sendBad: "Publish blocked by a verification failure",
  unreachable: "Refresh incomplete: a server request failed",
  reconnected: "Refresh requests succeeded again",
  bad: "Refresh rejected data that failed verification",
  verified: "Refresh no longer reports a verification failure",
  removed: "Chat removed from this device",
  named: "Local contacts updated",
  server: "Default server saved on this device",
  storage: "Local storage operation failed",
});

export function isEventCode(code) {
  return typeof code === "string" && Object.hasOwn(eventLabels, code);
}

// Oldest first, as stored. Project the two diagnostic fields, not the record.
export function eventRecords(list) {
  const records = [];
  if (!Array.isArray(list)) return records;
  for (const entry of list) {
    if (!entry || typeof entry !== "object" || !Object.hasOwn(entry, "time") || !Object.hasOwn(entry, "code")) continue;
    const { time, code } = entry;
    // Date's supported range, in whole milliseconds since the epoch.
    if (Number.isSafeInteger(time) && time >= 0 && time <= 8.64e15 && isEventCode(code)) {
      records.push({ time, code });
    }
  }
  return records;
}

export function eventsJsonl(list) {
  return eventRecords(list).map((record) => `${JSON.stringify(record)}\n`).join("");
}

export function pollEvents(before, after) {
  const events = [];
  if (after.failed && !before?.failed) events.push("unreachable");
  if (!after.failed && before?.failed) events.push("reconnected");
  if (after.bad && !before?.bad) events.push("bad");
  if (!after.bad && before?.bad) events.push("verified");
  return events;
}
