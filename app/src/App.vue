<script setup>
import { computed, nextTick, onMounted, onUnmounted, provide, ref, shallowRef, watch } from "vue";
import AppIcon from "./AppIcon.vue";
import IconButton from "./IconButton.vue";
import InlineEdit from "./InlineEdit.vue";
import ReadCode from "./ReadCode.vue";
import Scan from "./Scan.vue";
import ServerBuildCheck from "./ServerBuildCheck.vue";
import ShareCode from "./ShareCode.vue";
import { chatRows } from "./chat-list.js";
import { badResponse, client, ContactInputError, DEFAULT_POLL_SECONDS, MAX_POLL_SECONDS, NAME_LIMIT, SIGNING_KEY_LENGTH } from "./ddd.js";
import { eventLabels, eventsJsonl, EVENT_LIMIT, pollEvents } from "./events.js";
import { render } from "./markdown.js";
import { availableRoute, routeFromHash, routeHash } from "./routes.js";
import { serverUrl } from "./server.js";
import "./style.css";
import { loadTransport, transportHost, transportUrl, unloadTransport } from "./transport.js";

const ddd = client();
const build = __DDD_BUILD__;
const brandIcon = `${import.meta.env.BASE_URL}icon.svg`;
const tabs = [["chats", "Chats"], ["contacts", "Contacts"], ["events", "Events"], ["settings", "Settings"], ["help", "Help"]];
const parentTabs = { archived: "chats", "chat-options": "chats", new: "chats", join: "chats", chat: "chats", "chat-settings": "chats", "new-contact": "contacts" };
const route = ref({ view: "chats" });
const currentHash = computed(() => routeHash(route.value));
const screen = computed(() => route.value.view);
const activeTab = computed(() => parentTabs[screen.value] ?? screen.value);
const key = computed(() => route.value.key);
const chats = ref([]);
const activeChats = computed(() => chats.value.filter((c) => !c.archived));
const archivedChats = computed(() => chats.value.filter((c) => c.archived));
const rows = computed(() => chatRows(screen.value === "archived" ? archivedChats.value : activeChats.value));
const open = computed(() => chats.value.find((c) => c.key === key.value));
const drafts = ref({});
const names = ref({});
const events = ref([]);
const myId = ref("");
const server = ref("");
const serverInputAttrs = { inputmode: "url", spellcheck: false, autocapitalize: "off", autocomplete: "off", placeholder: "https://ddd.example" };
const transport = ref("");
const transportInputAttrs = { inputmode: "url", spellcheck: false, autocapitalize: "off", autocomplete: "off", placeholder: "https://example.org/customTransport.js" };
// The masthead fallback: the saved module URL's host is all the app knows
// of a transport — never that the module loaded or works. A mounted
// portal's shadow root replaces it.
const transportMark = computed(() => transportHost(transport.value));
// The transport's settings host: one element for the app's whole
// lifetime, parked (hidden) out of sight whenever Settings → Transport
// isn't showing it. Moving the element — never re-creating it — keeps
// whatever a loaded module mounted inside it alive across screen
// switches and back; a DOM move preserves shadow trees.
const transportSettings = ref();
const transportPark = ref();
const transportSettingsSlot = ref();
watch([screen, transport], ([view]) => {
  const host = transportSettings.value;
  const home = view === "settings" && transportSettingsSlot.value ? transportSettingsSlot.value : transportPark.value;
  if (host && home) home.appendChild(host);
}, { flush: "post" });
const pollSeconds = ref(DEFAULT_POLL_SECONDS);
const ready = ref(false);
const fatal = ref(false);
const storageIssue = ref(false);
const toast = ref("");
let toastTimer;
const channel = typeof BroadcastChannel === "function" ? new BroadcastChannel("ddd") : null;
const changed = () => channel?.postMessage("changed");
let revision = 0;

async function reload() {
  const requested = ++revision;
  const [workspace, labels, activity, cadence] = await Promise.all([ddd.snapshot(), ddd.names(), ddd.events(), ddd.pollCadence()]);
  if (requested !== revision) return;
  pollSeconds.value = cadence;
  myId.value = workspace.id;
  const previousServers = new Map(chats.value.map((chat) => [chat.key, chat.server]));
  for (const { key, server } of workspace.chats) {
    if (previousServers.has(key) && previousServers.get(key) !== server) {
      delete failures.value[key];
      outcomes.delete(key);
    }
  }
  chats.value = workspace.chats;
  if (workspace.id) {
    const keys = new Set(workspace.chats.map((c) => c.key));
    for (const key of Object.keys(drafts.value)) if (!keys.has(key)) delete drafts.value[key];
  }
  names.value = labels;
  events.value = activity;
  storageIssue.value = false;
}
function notice(text) {
  toast.value = text;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (toast.value = ""), 5200);
}
function storageFailed() {
  storageIssue.value = true;
}
async function record(...codes) {
  try {
    for (const code of codes) await ddd.event(code);
    events.value = await ddd.events();
    changed();
  } catch {
    storageFailed();
  }
}
async function updateViews() {
  await reload().catch(storageFailed);
  changed();
}
if (channel) channel.onmessage = () => reload().catch(storageFailed);

const failures = ref({});
const polling = ref(false);
const outcomes = new Map();
const badMembers = (chat) => chat.members.filter((m) => chat.status[m.author]?.bad);
const pollAll = () => {
  if (pollSeconds.value > 0) return pollChats(activeChats.value);
};
function refresh() {
  if (open.value && !open.value.archived) return pollChats([open.value]);
}
async function pollChats(batch) {
  if (!ready.value || polling.value) return;
  const pollingId = myId.value;
  if (!pollingId) {
    await reload().catch(storageFailed);
    return;
  }
  if (!batch.length) return;
  polling.value = true;
  try {
    const polled = await Promise.all(batch.map(async (chat) => {
      const errors = await ddd.poll(chat.key).catch(() => [{ author: null }]);
      return { key: chat.key, server: chat.server, failed: errors.some((e) => !e.bad), bad: errors.some((e) => e.bad) };
    }));
    await reload();
    if (myId.value !== pollingId) return;
    const codes = new Set();
    for (const result of polled) {
      const chat = chats.value.find((c) => c.key === result.key);
      if (!chat || chat.archived || chat.server !== result.server) continue;
      failures.value[chat.key] = result;
      const current = { failed: result.failed, bad: result.bad || badMembers(chat).length > 0 };
      for (const code of pollEvents(outcomes.get(chat.key), current)) codes.add(code);
      outcomes.set(chat.key, current);
    }
    if (codes.size) await record(...codes);
    else changed();
  } catch {
    storageFailed();
  } finally {
    polling.value = false;
  }
}

onMounted(async () => {
  try {
    server.value = await ddd.server();
    await reload();
  } catch {
    fatal.value = true;
    return;
  }
  // A saved transport loads before the first request, so it sees them
  // all. A slow one holds startup for at most 5 s, then loads on its own.
  try {
    transport.value = await ddd.transport();
  } catch {
    // No saved transport.
  }
  if (transport.value) {
    await Promise.race([applyTransport(transport.value), new Promise((r) => setTimeout(r, 5000))]);
  }
  ready.value = true;
});
watch([ready, myId, pollSeconds], ([loaded, id, seconds], _, onCleanup) => {
  if (!loaded || !id || seconds === 0) return;
  pollAll();
  const timer = setInterval(pollAll, seconds * 1000);
  onCleanup(() => clearInterval(timer));
});
onUnmounted(() => {
  clearTimeout(toastTimer);
  channel?.close();
});

const theme = ref("system");
const iconsOnly = ref(false);
provide("iconsOnly", iconsOnly);
const systemDark = window.matchMedia("(prefers-color-scheme: dark)");
function setThemeColor() {
  const dark = theme.value === "dark" || theme.value === "system" && systemDark.matches;
  document.querySelector('meta[name="theme-color"]')?.setAttribute("content", dark ? "#201a1b" : "#fdfbfa");
}
systemDark.addEventListener("change", setThemeColor);
onUnmounted(() => systemDark.removeEventListener("change", setThemeColor));
try {
  const saved = localStorage.getItem("ddd-theme");
  if (["system", "light", "dark"].includes(saved)) theme.value = saved;
  iconsOnly.value = localStorage.getItem("ddd-icons-only") === "true";
} catch {
  // Appearance still works for this page when browser preferences can't be saved.
}
watch(theme, (value) => {
  document.documentElement.dataset.theme = value;
  setThemeColor();
  try { localStorage.setItem("ddd-theme", value); } catch { /* optional */ }
}, { immediate: true });
watch(iconsOnly, (value) => {
  try { localStorage.setItem("ddd-icons-only", String(value)); } catch { /* optional */ }
});

const short = (id) => id.slice(0, 8);
const label = (id) => names.value[id] || `Member ${short(id)}`;
function who(chat, author) {
  if (author === null) return "Me";
  const member = chat.members.find((m) => m.author === author);
  return member ? label(member.id) : "Unknown member";
}
const dateTime = (seconds) => new Date(seconds * 1000).toLocaleString([], { dateStyle: "medium", timeStyle: "short" });
const updatedTime = new Intl.DateTimeFormat([], { dateStyle: "short", timeStyle: "medium" });
const contacts = computed(() => [...new Set([
  ...Object.keys(names.value),
  ...chats.value.flatMap((c) => c.members.map((m) => m.id)),
])].sort((a, b) => label(a).localeCompare(label(b))));

const busy = ref(false);
const fieldError = ref("");
const linkFeedback = ref(null);
const cameraError = ref("");
const chatName = ref("");
const newServerInput = ref("");
const usableDefault = computed(() => {
  try { return serverUrl(server.value); }
  catch { return ""; }
});
const joinName = ref("");
const inviterId = ref("");
const shareServer = ref("");
const includeRoster = ref(false);
const checkedCode = shallowRef(null);
const selectedRoster = ref([]);
const publishedLinks = ref({});
const introOffer = ref(null);
const introError = ref("");
// The accept-reply expansion in Members: "paste", "scan", or closed (null).
const replyMode = ref(null);
const replyText = ref("");
// This chat's out-of-band invite, base64url, read from local state.
const oobCode = ref(null);
const oobError = ref("");
const expectedId = computed(() => route.value.withId);
const contactId = computed(() => route.value.contactId);
const contactFrom = computed(() => route.value.from);
const nickname = ref("");
const contactIdentity = ref("");
const contactError = ref(null);
const contactChats = computed(() => chatRows(chats.value.filter((chat) => chat.members.some((member) => member.id === contactId.value))));
const currentInvite = computed(() => publishedLinks.value.key === key.value && publishedLinks.value.add
  ? publishedLinks.value.add
  : open.value?.invite);
const suggestedShareServer = computed(() => screen.value === "join" ? usableDefault.value
  : currentInvite.value?.server || open.value?.server);
const reviewHeading = ref();
const linkHeading = ref();
const replyHeading = ref();
const introHeading = ref();
const inviteReady = ref();
const chatAction = ref("");
const chatDialog = ref();
const chatActionError = ref("");
const restoreError = ref("");
const confirmClear = ref(false);
const heading = ref();
const signingKeyInput = ref();
const identityDialog = ref();
const identityAction = ref("");
const identityError = ref("");
let confirmedId;

const nestedHeading = computed(() => {
  const page = (title, back, view, params) => ({ title, back: `Back to ${back}`, href: routeHash({ view, ...params }) });
  switch (screen.value) {
    case "archived": return page("Archived chats", "Chats", "chats");
    case "chat-options": return page("New chat", "Chats", "chats");
    case "new": return expectedId.value
      ? page("New chat", "contact", "contacts", { contactId: expectedId.value })
      : page("New chat", "Chats", "chats");
    case "join": return page("Join a chat", "Chats", "chats");
    case "new-contact": return page("New contact", "Contacts", "contacts");
    case "chat": return open.value && (open.value.archived
      ? page(open.value.name, "archived chats", "archived")
      : page(open.value.name, "Chats", "chats"));
    case "chat-settings": return open.value && page("Chat Settings", "chat", "chat", { key: key.value });
    case "contacts": return contactId.value && (contactFrom.value
      ? page(label(contactId.value), "Chat Settings", "chat-settings", { key: contactFrom.value })
      : page(label(contactId.value), "Contacts", "contacts"));
  }
});

async function setUpIdentity(file) {
  if (busy.value || myId.value) return;
  if (file && file.size !== SIGNING_KEY_LENGTH) {
    identityError.value = "Choose a raw 32-byte signing key file.";
    return;
  }
  busy.value = true;
  identityError.value = "";
  try {
    if (file) await ddd.importSigningKey(file);
    else await ddd.generateSigningKey();
    changed();
    await reload();
  } catch {
    await reload().catch(storageFailed);
    identityError.value = "Couldn’t save a signing key on this device.";
  } finally {
    busy.value = false;
  }
}

function importIdentity(event) {
  const file = event.target.files[0];
  event.target.value = "";
  if (file) setUpIdentity(file);
}

async function confirmIdentity(action) {
  confirmedId = myId.value;
  identityAction.value = action;
  identityError.value = "";
  await nextTick();
  identityDialog.value.showModal();
}

async function applyIdentityAction() {
  if (busy.value) return;
  busy.value = true;
  identityError.value = "";
  try {
    if (identityAction.value === "download") {
      const file = await ddd.signingKeyFile(confirmedId);
      const url = URL.createObjectURL(file);
      try {
        const link = document.createElement("a");
        link.href = url;
        link.download = "ddd-signing-key.bin";
        link.click();
      } finally {
        setTimeout(() => URL.revokeObjectURL(url), 1000);
      }
      identityDialog.value?.close();
    } else {
      await ddd.deleteSigningKey(confirmedId);
      identityDialog.value?.close();
      myId.value = "";
      ++revision; // Discard any reload that began before the deletion.
      changed();
      await reload().catch(storageFailed);
      nextTick(() => heading.value?.focus());
    }
  } catch {
    identityError.value = "Couldn’t complete this action. The signing key may have changed in another tab.";
  } finally {
    busy.value = false;
  }
}

function clearCodeError() {
  fieldError.value = cameraError.value = "";
  linkFeedback.value = null;
  checkedCode.value = null;
  selectedRoster.value = [];
}
function applyRoute(next) {
  if (key.value !== next.key && publishedLinks.value.key !== next.key) publishedLinks.value = {};
  route.value = next;
  const { view } = next;
  clearCodeError();
  shareServer.value = "";
  includeRoster.value = false;
  inviterId.value = "";
  introOffer.value = null;
  introError.value = "";
  restoreError.value = "";
  confirmClear.value = false;
  identityError.value = "";
  replyMode.value = null;
  replyText.value = "";
  if (view === "new") newServerInput.value = server.value;
  if (view === "new-contact") {
    nickname.value = contactIdentity.value = "";
    contactError.value = null;
  }
  if (view === "chat-settings") loadOobInvite();
  nextTick(() => heading.value?.focus());
}
watch(myId, (id, previous) => {
  if (previous && id !== previous) {
    publishedLinks.value = {};
    clearCodeError();
    introOffer.value = null;
    oobCode.value = null;
    oobError.value = "";
  }
});

function syncRoute() {
  if (busy.value) return;
  const requested = routeFromHash(location.hash);
  if (requested.view !== "help" && (!ready.value || !myId.value)) {
    if (screen.value === "help") applyRoute({ view: "chats" });
    return;
  }
  const next = availableRoute(requested, chats.value, contacts.value);
  const hash = routeHash(next);
  if (hash !== location.hash) history.replaceState(null, "", hash);
  if (hash !== currentHash.value) applyRoute(next);
}
watch([ready, myId, busy, chats, contacts], syncRoute);
onMounted(() => {
  window.addEventListener("hashchange", syncRoute);
  syncRoute();
});
onUnmounted(() => window.removeEventListener("hashchange", syncRoute));

function go(view, chatKey = null, params = {}, replace = false) {
  if (busy.value) return;
  // Honor a browser navigation made while a storage operation was busy.
  if (myId.value && location.hash !== currentHash.value) {
    syncRoute();
    return;
  }
  const hash = routeHash({ view, key: chatKey, ...params });
  if (hash !== location.hash) {
    if (replace) history.replaceState(null, "", hash);
    else history.pushState(null, "", hash);
  }
  syncRoute();
}
// The invite itself, base64url, is local state: read it fresh whenever
// Chat Settings opens or the roster choice changes.
async function loadOobInvite() {
  oobCode.value = null;
  oobError.value = "";
  if (!open.value?.writable || open.value.archived) return;
  const k = key.value;
  try {
    const code = await ddd.oobInvite(k, includeRoster.value);
    if (screen.value === "chat-settings" && key.value === k) oobCode.value = code;
  } catch {
    if (screen.value === "chat-settings" && key.value === k) oobError.value = "Couldn’t read this chat’s invite on this device.";
  }
}
watch(includeRoster, () => { if (screen.value === "chat-settings") loadOobInvite(); });

function clearReplyLink() {
  publishedLinks.value = { ...publishedLinks.value, return: undefined };
  clearCodeError();
}

async function cameraUnavailable() {
  cameraError.value = "Camera unavailable. Check permissions or paste the link.";
  await record("camera");
}
const inputProblems = {
  "not a read share code": "This isn’t a DDD link. Check that you’ve pasted all of it.",
  "not a DDD code": "This isn’t a DDD link or out-of-band code. Check that you’ve pasted all of it.",
  "That is your own invite.": "That’s your invite link. Use the one you received.",
  "That is your own reply.": "That’s your reply link. Use the one you received.",
  "Enter the share server.": "Open Link options and enter the share server URL.",
};
const verificationProblems = {
  "not a chat invite": "This link doesn’t contain a valid invite.",
  "not a chat certificate": "This link doesn’t contain a valid reply.",
  "the chat certificate doesn't check": "The member’s certificate didn’t verify for this chat.",
  "an invite for another chat": "This invite is for a different chat.",
  "the identity doesn't match": "The identity doesn’t match the selected contact.",
  "this author already has a different identity": "This author already has a different accepted identity.",
};

async function saveServer(value) {
  const valid = serverUrl(value);
  busy.value = true;
  try {
    await ddd.setServer(valid);
    server.value = valid;
    notice("Default server saved. Existing chats keep their own server.");
    await record("server");
  } catch {
    throw new Error("Couldn’t save the server on this device.");
    await record("storage");
  } finally {
    busy.value = false;
  }
}

// A saved transport loads quietly at each app start; loading it from
// Settings reports the outcome as a toast. Nothing blocks or reaches the
// Events log.
async function applyTransport(url, report = false) {
  try {
    await loadTransport(url);
    if (report) notice("Ok: transport module loaded.");
  } catch (e) {
    if (report) notice(`Fail: transport module not loaded. ${e.message}`);
  }
}

async function saveTransport(value) {
  const valid = transportUrl(value);
  busy.value = true;
  try {
    await ddd.setTransport(valid);
    transport.value = valid;
  } catch {
    throw new Error("Couldn’t save the transport module URL on this device.");
  } finally {
    busy.value = false;
  }
  if (valid) await applyTransport(valid, true);
  // The widget leaves with the knob: a cooperating module uninstalls.
  else await unloadTransport();
}

async function saveChatServer(value) {
  const valid = serverUrl(value);
  const chatKey = key.value;
  busy.value = true;
  try {
    await ddd.setChatServer(chatKey, valid, myId.value);
    await updateViews();
    notice("Chat server updated on this device.");
  } catch {
    throw new Error("Couldn’t save the chat server on this device.");
  } finally {
    busy.value = false;
  }
}

async function saveChatName(value) {
  busy.value = true;
  try {
    await ddd.renameChat(key.value, value, myId.value);
    await updateViews();
    notice("Chat name saved on this device.");
  } catch (error) {
    if (error instanceof RangeError) throw error;
    throw new Error("Couldn’t save the chat name on this device.");
  } finally {
    busy.value = false;
  }
}

async function saveCadence(value) {
  const seconds = value === "" ? NaN : Number(value);
  busy.value = true;
  try {
    await ddd.setPollCadence(seconds);
    pollSeconds.value = seconds;
    await updateViews();
    notice(seconds === 0 ? "Automatic polling is off." : "Polling cadence saved.");
  } catch (error) {
    if (error instanceof RangeError) throw error;
    throw new Error("Couldn’t save the polling cadence on this device.");
  } finally {
    busy.value = false;
  }
}

async function start() {
  if (busy.value) return;
  fieldError.value = "";
  let chosen;
  try { chosen = serverUrl(newServerInput.value); }
  catch (e) { fieldError.value = e.message; return; }
  const withId = expectedId.value;
  let k;
  busy.value = true;
  try {
    k = await ddd.start(chatName.value.trim() || "Untitled chat", chosen);
    chatName.value = "";
    await record("started");
    if (chosen !== usableDefault.value) {
      try {
        await ddd.setServer(chosen);
        server.value = chosen;
        await record("server");
      } catch {
        notice("Chat created, but the server couldn’t be saved as the default.");
        await record("storage");
      }
    }
    await updateViews();
  } catch {
    notice("Couldn’t start a chat on this device.");
    await record("storage");
  } finally {
    busy.value = false;
  }
  if (k && chats.value.some((c) => c.key === k)) go("chat-settings", k, withId ? { withId } : {});
}

function codeError(e, fallback, scope) {
  const message = e?.message ?? String(e);
  if (Object.hasOwn(verificationProblems, message) || badResponse(e)) {
    const reason = Object.hasOwn(verificationProblems, message) ? ` ${verificationProblems[message]}` : "";
    linkFeedback.value = { type: "bad", text: `Verification failed.${reason} The data wasn’t used.`, scope };
    return record("rejected");
  }
  const urlProblem = /^(This page needs an HTTPS|Use an HTTP|Enter a full server)/.test(message);
  linkFeedback.value = { type: "error", text: Object.hasOwn(inputProblems, message) ? inputProblems[message]
    : urlProblem ? "Use an HTTP(S) server URL allowed by this browser." : fallback, scope };
}

async function readCode(text) {
  if (busy.value || !text || screen.value !== "join") return;
  clearCodeError();
  introOffer.value = null;
  busy.value = true;
  try {
    checkedCode.value = await ddd.previewInvite(text, shareServer.value || suggestedShareServer.value, inviterId.value || undefined);
    if (checkedCode.value) {
      nextTick(() => reviewHeading.value?.focus());
      if (checkedCode.value.badRoster) await record("rejected");
    } else {
      linkFeedback.value = { type: "missing", text: "This invite link is unavailable. Ask for a fresh link." };
    }
  } catch (e) {
    await codeError(e, "Couldn’t check the invite. Check your connection and try again.");
  } finally {
    busy.value = false;
  }
}

/** Check a pasted or scanned reply in Chat Settings. */
async function readReply(text) {
  if (busy.value || !text) return;
  if (!open.value?.writable || open.value.archived) return;
  clearCodeError();
  busy.value = true;
  try {
    const fallback = shareServer.value || currentInvite.value?.server || open.value?.server;
    checkedCode.value = await ddd.previewReply(key.value, text, fallback, expectedId.value || undefined);
    if (checkedCode.value) nextTick(() => replyHeading.value?.focus());
    else linkFeedback.value = { type: "missing", text: "This reply is unavailable. Ask for a fresh link.", scope: "reply" };
  } catch (e) {
    await codeError(e, "Couldn’t check the reply. Check your connection and try again.", "reply");
  } finally {
    busy.value = false;
  }
}

function resetReply() {
  clearCodeError();
  introOffer.value = null;
  replyText.value = "";
}

/** Opening either accept-reply button starts a fresh check; clicking it again closes. */
function openReply(mode) {
  if (busy.value) return;
  if (replyMode.value === mode) {
    replyMode.value = null;
    return;
  }
  replyMode.value = mode;
  resetReply();
}

/** A scanned reply stops the camera and lands in the paste box, as ReadCode does. */
function scannedReply(text) {
  replyMode.value = "paste";
  replyText.value = text;
  readReply(text);
}

async function acceptCode() {
  const offer = checkedCode.value;
  if (!offer || busy.value) return;
  let joined;
  let accepted = false;
  busy.value = true;
  linkFeedback.value = null;
  try {
    if (offer.invite) {
      joined = await ddd.acceptInvite(offer, joinName.value.trim() || "Untitled chat", selectedRoster.value);
      publishedLinks.value = { key: joined.key, return: { code: joined.reply, server: offer.shareServer, skipped: joined.skipped, inviter: offer.inviter.id } };
      joinName.value = "";
      await record("joined", "shared", ...(joined.skipped ? ["rejected"] : []));
    } else {
      const added = await ddd.acceptMember(key.value, offer, expectedId.value || undefined);
      if (added) await record("added");
      introOffer.value = offer;
    }
    accepted = true;
    clearCodeError();
    await updateViews();
  } catch (e) {
    await codeError(e, offer.invite ? "Couldn’t join and publish your reply link. Check the share server and try again."
      : "Couldn’t accept this reply on this device.", offer.invite ? undefined : "reply");
  } finally {
    busy.value = false;
  }
  if (joined) nextTick(() => linkHeading.value?.focus());
  else if (accepted) nextTick(() => introHeading.value?.focus());
  if (joined || accepted) pollAll();
}

async function publishCode(mode, fallback, chatKey = key.value) {
  if (busy.value) return;
  const k = chatKey;
  const reply = mode === "return";
  linkFeedback.value = null;
  busy.value = true;
  try {
    const server = serverUrl(shareServer.value || (fallback ?? suggestedShareServer.value));
    const code = await ddd.publishCode(k, server, { roster: includeRoster.value, reply });
    publishedLinks.value = { ...publishedLinks.value, key: k, [reply ? "return" : "add"]: { code, server, at: Date.now() } };
    await record("shared");
    nextTick(() => (reply ? linkHeading : inviteReady).value?.focus());
  } catch (e) {
    await codeError(e, "Couldn’t create the link. Check the share server and try again.");
  } finally {
    busy.value = false;
  }
}

function introStatus(chat, intro) {
  const accepted = chat.members.find((m) => m.author === intro.author);
  if (intro.author === chat.key || accepted?.id === intro.id) return "accepted";
  if (accepted) return "conflict";
  return "pending";
}

async function acceptIntro(intro) {
  if (busy.value) return;
  introError.value = "";
  let accepted = false;
  busy.value = true;
  try {
    accepted = await ddd.acceptMember(key.value, { ...intro, ownId: myId.value });
    if (accepted) await record("added");
    notice("Introduction accepted on this device.");
    await updateViews();
  } catch (e) {
    await codeError(e, "Couldn’t accept this introduction on this device.");
    introError.value = linkFeedback.value.text;
    linkFeedback.value = null;
  } finally {
    busy.value = false;
  }
  if (accepted) pollAll();
}

async function publishIntro(author) {
  if (busy.value || sending.value[key.value]) return;
  let goToChat = false;
  busy.value = true;
  try {
    await ddd.introduce(key.value, author);
    if (introOffer.value?.author === author) {
      goToChat = true;
    }
    notice("Introduction published. Other members can choose to accept it.");
    await record("published");
    await updateViews();
  } catch {
    notice("Couldn’t publish the introduction.");
    await record("sendFailed");
  } finally {
    busy.value = false;
  }
  if (goToChat) go("chat", key.value);
}

async function saveName(value) {
  busy.value = true;
  try {
    await ddd.name(contactId.value, value);
    await record("named");
    await updateViews();
    notice(value.trim() ? "Display name saved on this device." : "Display name cleared.");
  } catch {
    await record("storage");
    throw new Error("Couldn’t save that name on this device.");
  } finally {
    busy.value = false;
  }
}

async function addContact() {
  if (busy.value) return;
  contactError.value = null;
  busy.value = true;
  let saved = false;
  try {
    await ddd.addContact(contactIdentity.value, nickname.value);
    await updateViews();
    saved = true;
  } catch (e) {
    contactError.value = e instanceof ContactInputError
      ? e
      : { message: "Couldn’t save this contact on this device." };
  } finally {
    busy.value = false;
  }
  if (saved) {
    go("contacts");
    notice("Contact saved on this device.");
  }
}

const sending = ref({});
const sendError = ref({});
const draft = computed({
  get: () => drafts.value[key.value] ?? "",
  set: (text) => {
    drafts.value[key.value] = text;
    delete sendError.value[key.value];
  },
});
const transcript = ref();
function scrollToEnd() {
  if (transcript.value) transcript.value.scrollTop = transcript.value.scrollHeight;
}
watch([screen, key], () => nextTick(scrollToEnd));
watch(() => open.value?.log, () => {
  const el = transcript.value;
  if (el && el.scrollHeight - el.scrollTop - el.clientHeight < 100) nextTick(scrollToEnd);
});

async function send() {
  const k = key.value;
  const text = draft.value;
  if (!open.value?.writable || open.value.archived || !text.trim() || sending.value[k]) return;
  sending.value[k] = true;
  delete sendError.value[k];
  try {
    await ddd.send(k, text);
    if (drafts.value[k] === text) delete drafts.value[k];
    notice("Published to server. Receipt isn’t tracked.");
    await record("published");
    await updateViews();
    if (key.value === k) scrollToEnd();
  } catch (e) {
    const error = e?.message ?? String(e);
    const bad = badResponse(e);
    sendError.value[k] = error === "too large for one blob" || error.startsWith("server: 413 ")
      ? "This message is too large for one blob. Shorten it and try again."
      : bad
        ? "Data failed verification during publish. It wasn’t used. Your draft was kept."
        : "Couldn’t confirm publishing. Check the server and connection. Your draft was kept.";
    await record(bad ? "sendBad" : "sendFailed");
  } finally {
    delete sending.value[k];
  }
}

async function confirmChatAction(action) {
  chatAction.value = action;
  chatActionError.value = "";
  await nextTick();
  chatDialog.value?.showModal();
}

async function setArchived(archived) {
  const chat = open.value;
  if (busy.value || !chat || sending.value[chat.key]) return;
  busy.value = true;
  restoreError.value = chatActionError.value = "";
  try {
    await ddd.setArchived(chat.key, archived, myId.value);
    if (archived) chatDialog.value?.close();
    await updateViews();
    notice(archived ? "Chat archived on this device." : "Chat restored on this device.");
  } catch {
    if (archived) chatActionError.value = "Couldn’t archive this chat on this device.";
    else restoreError.value = "Couldn’t restore this chat on this device.";
  } finally {
    busy.value = false;
  }
}

async function remove() {
  const chat = open.value;
  if (busy.value || !chat) return;
  const k = chat.key;
  let removed = false;
  busy.value = true;
  chatActionError.value = "";
  try {
    await ddd.remove(k);
    removed = true;
    chatDialog.value?.close();
    delete drafts.value[k];
    delete failures.value[k];
    delete sendError.value[k];
    outcomes.delete(k);
    await record("removed");
    await updateViews();
    notice("Chat removed from this device.");
  } catch {
    chatActionError.value = "Couldn’t remove this chat from this device.";
    await record("storage");
  } finally {
    busy.value = false;
  }
  if (removed) go(chat.archived ? "archived" : "chats", null, {}, true);
}

function downloadEvents() {
  const jsonl = eventsJsonl(events.value);
  if (!jsonl) return;
  const link = document.createElement("a");
  let url;
  try {
    url = URL.createObjectURL(new Blob([jsonl], { type: "application/jsonl;charset=utf-8" }));
    link.href = url;
    link.download = "ddd-events.jsonl";
    document.body.append(link);
    link.click();
  } catch {
    notice("Couldn’t download local events.");
  } finally {
    link.remove();
    if (url) setTimeout(() => URL.revokeObjectURL(url), 1000);
  }
}

async function clearEvents() {
  busy.value = true;
  try {
    await ddd.clearEvents();
    confirmClear.value = false;
    await updateViews();
    notice("Local events cleared.");
  } catch {
    fieldError.value = "Couldn’t clear events on this device.";
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <header class="site-header">
    <div class="frame masthead">
      <button class="wordmark" aria-label="DDD home" :title="iconsOnly ? 'DDD home' : undefined" :disabled="busy" @click="go('chats')">
        <img class="brand-icon" :src="brandIcon" alt="" width="32" height="32" /><span :class="{ 'visually-hidden': iconsOnly }">DDD</span>
      </button>
      <!-- The transport's widget: one <ddd-transport> host for the app's whole
           lifetime. A loaded module's portal attaches its own shadow root here,
           taking over from the fallback; everything inside is the transport's. -->
      <ddd-transport class="transport-slot">
        <span v-if="transportMark" class="pill" :title="`Custom transport module: ${transport}`">
          <span class="visually-hidden">Custom transport: </span>{{ transportMark }}
        </span>
      </ddd-transport>
      <nav class="nav" aria-label="Main">
        <IconButton v-for="[view, text] in tabs" :key="view" :icon="view" :label="text"
          :aria-current="activeTab === view ? 'page' : undefined" :disabled="busy" @click="go(view)" />
      </nav>
    </div>
  </header>

  <main class="frame" :class="{ conversation: screen === 'chat' }">
    <template v-if="screen === 'help'">
      <h1 ref="heading" tabindex="-1">Help</h1>
      <section class="panel stack">
        <h2>Identity</h2>
        <p>Your identity lets contacts recognize you across chats. You can share your verifying ID, but keep your signing key private. The server sees a different author key for each chat, not your identity.</p>
      </section>
      <section class="panel stack">
        <h2>Ref</h2>
        <p>A ref is a signed record that an author can update. In a chat, each author’s ref points to their newest message.</p>
      </section>
      <section class="panel stack">
        <h2>Blob</h2>
        <p>A blob is a chunk of bytes named by its fingerprint. Chat messages are encrypted before they’re uploaded as blobs, so the server can store them but can’t read them.</p>
      </section>
      <section class="panel stack">
        <h2>Chat</h2>
        <p>Share an invite link privately. The person who joins sends back a reply link so you can accept them. Other members can accept them from an introduction in the chat.</p>
      </section>
    </template>
    <p v-else-if="fatal" class="banner bad" role="alert">DDD couldn’t open local storage. Check that this browser allows site storage and reload.</p>
    <p v-else-if="!ready" class="muted" role="status">Starting…</p>
    <section v-else-if="!myId" class="panel stack">
      <h1 ref="heading" tabindex="-1">Set up your identity</h1>
      <p>Generate a signing key or import a raw 32-byte signing key file.</p>
      <p v-if="identityError" class="input-error" role="alert">{{ identityError }}</p>
      <div class="actions">
        <IconButton class="primary" icon="key" label="Generate" aria-label="Generate signing key" :disabled="busy" @click="setUpIdentity()" />
        <IconButton icon="upload" label="Import" aria-label="Import signing key" :disabled="busy" @click="signingKeyInput.click()" />
        <input ref="signingKeyInput" type="file" hidden @change="importIdentity" />
      </div>
    </section>
    <template v-else>
      <p v-if="storageIssue" class="banner bad" role="alert">Local storage couldn’t be updated. Some details may be out of date.</p>

      <div v-if="nestedHeading" class="nested-heading">
        <a class="nested-back" :href="busy ? undefined : nestedHeading.href" :aria-disabled="busy || undefined"
          :aria-label="nestedHeading.back" :title="nestedHeading.back">
          <AppIcon name="back" />
        </a>
        <h1 ref="heading" tabindex="-1" :title="nestedHeading.title">{{ nestedHeading.title }}</h1>
        <div v-if="screen === 'chat'" class="chat-tools">
          <small>
            Last updated:
            <time v-if="open.lastUpdated != null" :datetime="new Date(open.lastUpdated).toISOString()">{{ updatedTime.format(open.lastUpdated) }}</time>
            <span v-else>Never</span>
          </small>
          <div class="actions" role="group" aria-label="Chat actions">
            <IconButton icon="refresh" label="Refresh" :aria-busy="polling && !open.archived"
              :disabled="polling || open.archived" @click="refresh" />
            <IconButton icon="settings" label="Settings" aria-label="Chat Settings" :disabled="busy" @click="go('chat-settings', key)" />
          </div>
        </div>
      </div>

      <template v-if="screen === 'chats' || screen === 'archived'">
        <div v-if="screen === 'chats'" class="list-heading">
          <h1 ref="heading" tabindex="-1">Chats</h1>
          <div class="actions">
            <IconButton icon="join" label="Join" aria-label="Join a chat" :disabled="busy" @click="go('join')" />
            <IconButton class="primary" icon="plus" label="New" aria-label="New chat" :disabled="busy" @click="go('new')" />
          </div>
        </div>
        <ul v-if="rows.length" class="chat-list">
          <li v-for="{ chat: c, last, preview } in rows" :key="c.key">
            <a class="chat-row" :href="routeHash({ view: 'chat', key: c.key })">
              <span class="chat-row-main">
                <strong>{{ c.name }}</strong>
                <small>{{ c.members.length ? c.members.map((m) => label(m.id)).join(", ") : "No members added yet" }}</small>
                <small v-if="last" class="preview">{{ who(c, last.from) }}: {{ preview || "Message" }}</small>
              </span>
              <span class="chat-row-meta">
                <time v-if="last" class="muted" title="Time reported by the sender">{{ dateTime(last.time) }}</time>
                <span v-if="badMembers(c).length || failures[c.key]?.bad" class="pill danger">Verification failed</span>
              </span>
              <AppIcon class="row-chevron" name="forward" />
            </a>
          </li>
        </ul>
        <div v-else class="empty panel">
          <h2>{{ screen === "archived" ? "No archived chats" : "No chats" }}</h2>
          <p v-if="screen === 'chats'">Start a chat or join with an invite link.</p>
        </div>
        <div v-if="screen === 'chats'" class="actions">
          <IconButton class="plain" icon="archive" label="Archived" :disabled="busy" @click="go('archived')" />
        </div>
      </template>

      <template v-else-if="screen === 'chat-options'">
        <div class="panel actions">
          <IconButton class="primary" icon="plus" label="New" @click="go('new')" />
          <IconButton icon="join" label="Join" @click="go('join')" />
        </div>
      </template>

      <template v-else-if="screen === 'new'">
        <form class="panel stack" @submit.prevent="start">
          <p v-if="expectedId">Invite <strong>{{ label(expectedId) }}</strong></p>
          <label for="chat-name">Chat name <small>(only on this device)</small></label>
          <input id="chat-name" v-model="chatName" :maxlength="NAME_LIMIT" placeholder="e.g. Weekend plans" />
          <label for="new-server">Chat server</label>
          <input id="new-server" v-model="newServerInput" inputmode="url" spellcheck="false" autocapitalize="off" autocomplete="off"
            placeholder="https://ddd.example" :aria-invalid="!!fieldError" :aria-describedby="fieldError ? 'new-server-error' : undefined"
            @input="fieldError = ''" />
          <span v-if="fieldError" id="new-server-error" class="input-error" role="alert">{{ fieldError }}</span>
          <IconButton type="submit" class="primary" icon="forward" :label="busy ? 'Starting…' : 'Next'" :aria-busy="busy" :disabled="busy" />
          <details class="help">
            <summary>Which server should I use?</summary>
            <p>Enter the URL of a DDD server you can reach. This app doesn’t provide one. Creating the chat saves that server as your default.</p>
          </details>
        </form>
      </template>

      <template v-else-if="screen === 'new-contact'">
        <form class="panel stack" novalidate @submit.prevent="addContact">
          <label for="contact-name">Display name <small>(only on this device)</small></label>
          <input id="contact-name" v-model="nickname" :maxlength="NAME_LIMIT" required :aria-invalid="contactError?.field === 'name'"
            :aria-describedby="contactError?.field === 'name' ? 'contact-name-error' : undefined" @input="contactError = null" />
          <p v-if="contactError?.field === 'name'" id="contact-name-error" class="input-error" role="alert">{{ contactError.message }}</p>
          <label for="contact-identity">Verifying identity</label>
          <input id="contact-identity" v-model="contactIdentity" required spellcheck="false" autocapitalize="off" autocomplete="off"
            :aria-invalid="contactError?.field === 'identity'" :aria-describedby="contactError?.field === 'identity' ? 'contact-id-hint contact-id-error' : 'contact-id-hint'"
            @input="contactError = null" />
          <small id="contact-id-hint">Ask them for the verifying identity shown in their Settings.</small>
          <p v-if="contactError?.field === 'identity'" id="contact-id-error" class="input-error" role="alert">{{ contactError.message }}</p>
          <p v-if="contactError && !contactError.field" class="input-error" role="alert">{{ contactError.message }}</p>
          <IconButton icon="save" label="Add" aria-label="Add contact" type="submit" class="primary" :disabled="busy" />
        </form>
      </template>

      <template v-else-if="screen === 'join'">
        <p v-if="linkFeedback" class="banner" :class="{ bad: linkFeedback.type === 'bad', muted: linkFeedback.type === 'missing' }"
          :role="linkFeedback.type === 'missing' ? 'status' : 'alert'">{{ linkFeedback.text }}</p>
        <section v-if="publishedLinks.return" class="panel stack">
          <h2 ref="linkHeading" tabindex="-1">Your reply link</h2>
          <p>Send it back to <strong>{{ label(publishedLinks.return.inviter) }}</strong> so they can accept you.</p>
          <p v-if="publishedLinks.return.skipped" class="banner bad" role="alert">Some selected members conflict with an accepted identity and weren’t added.</p>
          <ShareCode :key="publishedLinks.return.code" :value="publishedLinks.return.code" label="Reply link" @event="record" @notice="notice" />
          <div class="actions">
            <IconButton class="primary" icon="chats" label="Open chat" :disabled="busy" @click="go('chat', publishedLinks.key)" />
            <IconButton icon="qr" :label="busy ? 'Creating…' : 'Update link'" :aria-busy="busy" :disabled="busy"
              @click="publishCode('return', publishedLinks.return.server, publishedLinks.key)" />
            <button class="plain" type="button" :disabled="busy" @click="clearReplyLink">Join another chat</button>
          </div>
        </section>
        <section v-else-if="checkedCode" class="panel stack">
          <h2 ref="reviewHeading" tabindex="-1">Invite verified</h2>
          <p>Invited by <strong>{{ label(checkedCode.inviter.id) }}</strong>.</p>
          <label for="join-name">Chat name <small>(optional, only on this device)</small></label>
          <input id="join-name" v-model="joinName" :maxlength="NAME_LIMIT" :disabled="busy" placeholder="e.g. Weekend plans" />
          <p v-if="checkedCode.badRoster" class="banner bad" role="alert">Some optional members failed verification and were skipped. You can still join.</p>
          <fieldset v-if="checkedCode.roster.length" class="stack roster-options">
            <legend>Optional members</legend>
            <small>Only the people you select here will be added alongside the inviter.</small>
            <label v-for="m in checkedCode.roster" :key="m.author" class="check-option">
              <input v-model="selectedRoster" type="checkbox" :value="m.author" :disabled="busy" /> {{ label(m.id) }}
            </label>
          </fieldset>
          <p>Joining accepts the inviter and creates a reply link to send back.</p>
          <div class="actions">
            <IconButton class="primary" icon="accept" label="Join chat" :disabled="busy" @click="acceptCode" />
            <button class="plain" type="button" :disabled="busy" @click="clearCodeError">Use another link</button>
          </div>
          <details class="help">
            <summary>Verification details</summary>
            <p>Verifying ID: <code>{{ checkedCode.inviter.id }}</code></p>
            <p>Chat server: <code>{{ checkedCode.chatServer }}</code></p>
            <p>A verified certificate doesn’t prove who sent the link. Only accept a link you were expecting.</p>
          </details>
        </section>
        <section v-else :key="currentHash" class="panel stack">
          <p>Scan or paste the invite link or code you received.</p>
          <p v-if="cameraError" class="input-error" role="alert">{{ cameraError }}</p>
          <ReadCode kind="invite" :busy="busy" @submit="readCode" @clear="clearCodeError" @camera="cameraUnavailable" />
          <details class="help">
            <summary>Link options</summary>
            <div class="stack">
              <label for="read-share-server">Share server <small>(if the link doesn’t include one)</small></label>
              <input id="read-share-server" v-model.trim="shareServer" v-bind="serverInputAttrs" :disabled="busy"
                :placeholder="suggestedShareServer || serverInputAttrs.placeholder" @input="clearCodeError" />
              <small>The share server holds the link. It can differ from the chat server.</small>
              <template v-if="contacts.length">
                <label for="inviter-id">Expected inviter</label>
                <select id="inviter-id" v-model="inviterId" :disabled="busy" @change="clearCodeError">
                  <option value="">No contact selected</option>
                  <option v-for="id in contacts" :key="id" :value="id">{{ label(id) }}</option>
                </select>
              </template>
            </div>
          </details>
        </section>
      </template>

      <template v-else-if="screen === 'chat' && open">
        <p v-if="open.archived" class="banner muted">Archived on this device.</p>
        <p v-if="badMembers(open).length" class="banner bad" role="alert">
          Verification failed for {{ badMembers(open).map((m) => label(m.id)).join(", ") }}. Data that failed checks was ignored.
        </p>
        <p v-if="failures[key]?.bad" class="banner bad" role="alert">A server response failed verification. It was ignored.</p>
        <p v-if="introError" class="banner bad" role="alert">{{ introError }}</p>
        <p v-if="!open.archived && failures[key]?.failed" class="banner muted">Last refresh was incomplete. Some messages may be unavailable.</p>
        <div ref="transcript" class="transcript" tabindex="0" role="region" aria-label="Conversation">
          <div v-if="!open.log.some((e) => !e.note)" class="empty">
            <h2>No messages yet</h2>
          </div>
          <ol v-if="open.log.length" class="messages">
            <li v-for="(e, i) in open.log" :key="`${e.rx}-${i}`" :class="{ note: e.note, mine: e.from === null }">
              <template v-if="e.note">{{ who(open, e.from) }}: {{ e.text }}</template>
              <article v-else>
                <div class="message-meta"><strong>{{ who(open, e.from) }}</strong> <small title="Time reported by the sender">{{ dateTime(e.time) }}</small></div>
                <div v-if="e.intro" class="message-text">
                  <p v-if="introStatus(open, e.intro) === 'conflict'" class="input-error" role="alert">Introduction conflicts with an accepted identity. It wasn’t used.</p>
                  <template v-else>
                    <p>Introduced <strong>{{ e.intro.author === key ? "you" : label(e.intro.id) }}</strong>.</p>
                    <template v-if="open.writable && !open.archived && e.intro.certificate && introStatus(open, e.intro) === 'pending'">
                      <p class="muted">Verified · Not in your roster</p>
                      <IconButton icon="plus" label="Accept introduction" :disabled="busy" @click="acceptIntro(e.intro)" />
                    </template>
                  </template>
                </div>
                <div v-else class="message-text" v-html="render(e.text)"></div>
              </article>
            </li>
          </ol>
        </div>
        <p v-if="!open.writable" class="banner muted">This chat is read-only without its original signing key.</p>
        <form v-if="!open.archived" class="composer stack" @submit.prevent="send">
          <label for="message">Message</label>
          <textarea
            id="message" v-model="draft" rows="3" :readonly="!open.writable"
            :aria-invalid="!!sendError[key]" :aria-describedby="sendError[key] ? 'send-error' : undefined"
            @keydown.ctrl.enter.prevent="send" @keydown.meta.enter.prevent="send"
          ></textarea>
          <span v-if="sendError[key]" id="send-error" class="input-error" role="alert">{{ sendError[key] }}</span>
          <div class="actions">
            <IconButton type="submit" class="primary" icon="send" :label="sending[key] ? 'Publishing…' : 'Send'"
              :aria-busy="!!sending[key]" :disabled="!open.writable || !draft.trim() || sending[key]" />
          </div>
          <details class="help">
            <summary>Formatting and shortcut</summary>
            <p>Use Markdown to format your message. Press Ctrl/⌘ + Enter to send.</p>
          </details>
        </form>
      </template>

      <template v-else-if="screen === 'chat-settings' && open">
        <section class="panel">
          <InlineEdit :key="key" label="Chat name" :value="open.name" hint="Only on this device."
            :input-attrs="{ maxlength: NAME_LIMIT, required: true }" :save="saveChatName" :disabled="busy" />
        </section>
        <section class="panel stack">
          <InlineEdit :key="key" label="Chat server" :value="open.server" :input-attrs="serverInputAttrs"
            hint="Other members must use the same server. Changing this URL doesn’t move messages or update other devices."
            :save="saveChatServer" :disabled="busy || sending[key]" />
          <ServerBuildCheck :key="`build:${key}`" label="chat server" :server="open.server" @notice="notice" />
        </section>
        <p v-if="failures[key]?.bad" class="banner bad" role="alert">A server response failed verification. It was ignored.</p>
        <section v-if="open.writable && !open.archived" class="panel stack">
          <h2>Invite</h2>
          <p class="muted">Share privately. Anyone who gets an invite can read this chat; expiry doesn’t take that access back.</p>
          <p v-if="expectedId">Inviting <strong>{{ label(expectedId) }}</strong>. A reply must verify as this contact.</p>
          <p v-if="linkFeedback && linkFeedback.scope !== 'reply'" class="banner" :class="{ bad: linkFeedback.type === 'bad', muted: linkFeedback.type === 'missing' }"
            :role="linkFeedback.type === 'missing' ? 'status' : 'alert'">{{ linkFeedback.text }}</p>
          <div class="stack">
            <div class="actions">
              <strong>Via link</strong>
              <IconButton icon="invite" :label="currentInvite ? 'Update link' : 'New link'" :disabled="busy" @click="publishCode('add')" />
            </div>
            <template v-if="currentInvite">
              <p ref="inviteReady" tabindex="-1">Invite link ready. Send it to the person you want to invite; they’ll send back a reply link.</p>
              <ShareCode :key="currentInvite.code" :value="currentInvite.code" label="Invite link" @event="record" @notice="notice" />
              <small v-if="currentInvite.at">Published {{ updatedTime.format(currentInvite.at) }}; links last about a day.</small>
            </template>
            <details class="help">
              <summary>Invite options</summary>
              <div class="stack">
                <label for="publish-share-server">Share server <small>(for the link, optional)</small></label>
                <input id="publish-share-server" v-model.trim="shareServer" v-bind="serverInputAttrs" :disabled="busy"
                  :placeholder="suggestedShareServer" @input="clearCodeError" />
                <small>The share server holds the link. It can differ from the chat server.</small>
                <ServerBuildCheck label="share server" :server="shareServer || suggestedShareServer" @notice="notice" />
                <label v-if="open.members.length" class="check-option">
                  <input v-model="includeRoster" type="checkbox" :disabled="busy" /> Include optional members
                </label>
                <small v-if="open.members.length">Applies to new links and the out-of-band invite. The recipient chooses whether to accept them.</small>
              </div>
            </details>
          </div>
          <ShareCode v-if="oobCode" :value="oobCode" label="Out-of-band invite" @event="record" @notice="notice">
            <template #heading><strong>Or out of band</strong></template>
            <p class="muted">The invite itself, with no share server. Anyone who gets it can join this chat.</p>
          </ShareCode>
          <p v-else-if="oobError" class="input-error" role="alert">{{ oobError }}</p>
          <template v-else>
            <div class="actions"><strong>Or out of band</strong></div>
            <p class="muted">Reading this chat’s invite…</p>
          </template>
        </section>
        <section class="panel stack">
          <div class="actions">
            <h2>Members</h2>
            <template v-if="open.writable && !open.archived">
              <IconButton icon="qr" label="Scan QR" :class="{ plain: replyMode === 'scan' }" :aria-expanded="replyMode === 'scan'"
                :disabled="busy" @click="openReply('scan')" />
              <IconButton icon="text" label="Paste" :class="{ plain: replyMode === 'paste' }" :aria-expanded="replyMode === 'paste'"
                :disabled="busy" @click="openReply('paste')" />
            </template>
          </div>
          <div v-if="open.writable && !open.archived && replyMode" class="stack">
            <p v-if="linkFeedback?.scope === 'reply'" class="banner" :class="{ bad: linkFeedback.type === 'bad', muted: linkFeedback.type === 'missing' }"
              :role="linkFeedback.type === 'missing' ? 'status' : 'alert'">{{ linkFeedback.text }}</p>
            <section v-if="introOffer" class="stack">
              <h2 ref="introHeading" tabindex="-1">{{ label(introOffer.id) }} is in your roster</h2>
              <template v-if="open.members.length > 1">
                <p>Introduce them so other members can choose to accept them.</p>
                <IconButton class="primary" icon="send" label="Introduce" :disabled="busy || sending[key]" @click="publishIntro(introOffer.author)" />
              </template>
              <IconButton :class="{ primary: open.members.length === 1 }" icon="chats" label="Open chat" :disabled="busy" @click="go('chat', key)" />
              <button class="plain" type="button" :disabled="busy" @click="resetReply">Check another reply</button>
            </section>
            <section v-else-if="checkedCode" class="stack">
              <h2 ref="replyHeading" tabindex="-1">Reply verified</h2>
              <p>Reply from <strong>{{ label(checkedCode.id) }}</strong>.</p>
              <div class="actions">
                <IconButton class="primary" icon="plus" label="Accept member" :disabled="busy" @click="acceptCode" />
                <button class="plain" type="button" :disabled="busy" @click="resetReply">Use another link</button>
              </div>
              <details class="help">
                <summary>Verification details</summary>
                <p>Verifying ID: <code>{{ checkedCode.id }}</code></p>
                <p>A verified certificate doesn’t prove who sent it. Only accept a reply you were expecting.</p>
              </details>
            </section>
            <template v-else-if="replyMode === 'scan'">
              <p v-if="cameraError" class="input-error" role="alert">{{ cameraError }}</p>
              <Scan @result="scannedReply" @error="cameraUnavailable" />
            </template>
            <form v-else class="stack code-input" @submit.prevent="readReply(replyText)">
              <label for="reply-code">Paste the reply link or out-of-band code</label>
              <textarea id="reply-code" v-model="replyText" rows="3" spellcheck="false" autocapitalize="off" autocomplete="off"
                placeholder="ddd:v1:read:… or the out-of-band code" :disabled="busy" @input="clearCodeError"></textarea>
              <IconButton type="submit" class="primary" icon="forward" :label="busy ? 'Checking…' : 'Check reply'"
                :aria-busy="busy" :disabled="!replyText.trim() || busy" />
            </form>
          </div>
          <ul class="rows">
            <li class="contact-row"><strong>Me</strong></li>
            <li v-for="m in open.members" :key="m.author" class="member-row">
              <a class="chat-row" :href="routeHash({ view: 'contacts', contactId: m.id, from: key })">
                <span class="chat-row-main">
                  <strong>{{ label(m.id) }}</strong>
                  <small v-if="open.status[m.author]?.note">{{ open.status[m.author].note }}</small>
                  <small v-if="open.status[m.author]?.bad" class="danger" role="alert">Verification failed; invalid data ignored.</small>
                </span>
                <AppIcon class="row-chevron" name="forward" />
              </a>
              <IconButton v-if="open.writable && !open.archived" icon="send" label="Introduce"
                :aria-label="`Introduce ${label(m.id)} to this chat`" :disabled="busy || sending[key]" @click="publishIntro(m.author)" />
            </li>
          </ul>
          <details class="help">
            <summary>Who’s in this list?</summary>
            <p>You and the members you accepted. There’s no server roster. To exclude someone, start a new chat.</p>
          </details>
        </section>
        <section class="panel stack">
          <h2>Archive &amp; delete</h2>
          <p>{{ open.archived ? "Archived on this device." : "Archive to hide this chat without deleting it." }} These changes affect only this device.</p>
          <p v-if="restoreError" class="input-error" role="alert">{{ restoreError }}</p>
          <div class="actions">
            <IconButton :icon="open.archived ? 'restore' : 'archive'" :label="open.archived ? 'Restore' : 'Archive'"
              :aria-haspopup="open.archived ? undefined : 'dialog'" :disabled="busy || sending[key]"
              @click="open.archived ? setArchived(false) : confirmChatAction('archive')" />
            <IconButton class="danger" icon="trash" label="Delete" aria-haspopup="dialog" :disabled="busy" @click="confirmChatAction('delete')" />
          </div>
        </section>
        <dialog ref="chatDialog" class="panel action-dialog" :class="{ danger: chatAction === 'delete' }"
          aria-labelledby="chat-action-title" aria-describedby="chat-action-warning" @cancel="busy && $event.preventDefault()">
          <div class="stack">
            <h2 id="chat-action-title">{{ chatAction === "delete" ? "Delete chat locally?" : "Archive chat?" }}</h2>
            <p id="chat-action-warning">
              {{ chatAction === "delete"
                ? "This removes the chat, messages, and draft from this device only. It won’t change the chat on the server or other devices."
                : "This hides the chat and stops polling it on this device. You can restore it from Archived." }}
            </p>
            <p v-if="chatActionError" class="input-error" role="alert">{{ chatActionError }}</p>
            <div class="actions">
              <IconButton icon="dismiss" label="Cancel" autofocus :disabled="busy" @click="chatDialog.close()" />
              <IconButton v-if="chatAction === 'delete'" class="danger" icon="trash" label="Delete" :disabled="busy" @click="remove" />
              <IconButton v-else icon="archive" label="Archive" :disabled="busy || sending[key]" @click="setArchived(true)" />
            </div>
          </div>
        </dialog>
      </template>

      <template v-else-if="screen === 'contacts'">
        <template v-if="!contactId">
          <div class="list-heading">
            <h1 ref="heading" tabindex="-1">Contacts</h1>
            <IconButton class="primary" icon="plus" label="New" aria-label="New contact" :disabled="busy" @click="go('new-contact')" />
          </div>
          <section class="panel" aria-labelledby="me-heading">
            <ShareCode :key="myId" :value="myId" label="Verifying ID" @event="record" @notice="notice">
              <template #heading><h2 id="me-heading">Me</h2></template>
              <p class="muted">Share your verifying ID so someone can add you to their Contacts.</p>
            </ShareCode>
          </section>
          <ul v-if="contacts.length" class="rows">
            <li v-for="id in contacts" :key="id">
              <a class="chat-row" :href="routeHash({ view: 'contacts', contactId: id })">
                <strong>{{ label(id) }}</strong><AppIcon class="row-chevron" name="forward" />
              </a>
            </li>
          </ul>
          <div v-else class="empty panel">
            <h2>No contacts</h2>
          </div>
        </template>
        <template v-else>
          <section class="panel stack">
            <p><strong>Identity:</strong> <code>{{ contactId }}</code></p>
            <InlineEdit :key="contactId" label="Display name" :value="names[contactId] ?? ''" :display="label(contactId)"
              hint="Leave blank to clear the name." :input-attrs="{ maxlength: NAME_LIMIT, placeholder: `Member ${short(contactId)}` }"
              :save="saveName" :disabled="busy" />
            <details class="help">
              <summary>About this contact</summary>
              <p>The name applies across chats on this device. It’s your label, not proof of someone’s real name.</p>
              <p>Compare the verifying ID directly with the person to confirm it’s theirs.</p>
            </details>
          </section>
          <section class="panel stack">
            <h2>Chats</h2>
            <ul v-if="contactChats.length" class="rows">
              <li v-for="{ chat } in contactChats" :key="chat.key">
                <a class="chat-row" :href="routeHash({ view: 'chat', key: chat.key })">
                  <strong class="chat-row-main">{{ chat.name }}</strong>
                  <span v-if="chat.archived" class="pill">Archived</span>
                  <AppIcon class="row-chevron" name="forward" />
                </a>
              </li>
            </ul>
            <p v-else class="muted">No chats with this contact.</p>
          </section>
        </template>
      </template>

      <template v-else-if="screen === 'events'">
        <div class="list-heading">
          <h1 ref="heading" tabindex="-1">Events</h1>
          <IconButton v-if="events.length" icon="download" label="Download" aria-label="Download JSONL" :disabled="busy" @click="downloadEvents" />
        </div>
        <ul v-if="events.length" class="rows event-list">
          <li v-for="(e, i) in events.slice().reverse()" :key="`${e.time}-${i}`" class="contact-row">
            <span>{{ eventLabels[e.code] }}</span>
            <time>{{ dateTime(e.time / 1000) }}</time>
          </li>
        </ul>
        <p v-else class="empty panel">No events recorded yet.</p>
        <div v-if="events.length && !confirmClear" class="actions">
          <IconButton icon="trash" label="Clear" aria-label="Clear history on this device" @click="confirmClear = true" />
        </div>
        <div v-if="confirmClear" class="actions">
          <IconButton class="danger" icon="trash" label="Clear" aria-label="Clear history on this device" :disabled="busy" @click="clearEvents" />
          <IconButton icon="dismiss" label="Cancel" :disabled="busy" @click="confirmClear = false; fieldError = ''" />
        </div>
        <p v-if="fieldError" class="input-error" role="alert">{{ fieldError }}</p>
        <details class="help">
          <summary>What’s recorded here?</summary>
          <p>This device keeps the latest {{ EVENT_LIMIT }} actions, refresh problems, and verification events. The download contains only their timestamps and event codes, never messages, links, URLs, keys, or raw errors.</p>
        </details>
      </template>

      <template v-else-if="screen === 'settings'">
        <h1 ref="heading" tabindex="-1">Settings</h1>
        <section class="panel stack" aria-labelledby="appearance-heading">
          <h2 id="appearance-heading">Appearances</h2>
          <label for="theme">Theme</label>
          <select id="theme" v-model="theme">
            <option value="system">Follow system</option><option value="light">Light</option><option value="dark">Dark</option>
          </select>
          <label class="check-row"><input v-model="iconsOnly" type="checkbox" /> Icons only</label>
        </section>
        <section class="panel stack server-settings" aria-labelledby="server-heading">
          <h2 id="server-heading">Server</h2>
          <InlineEdit label="Default server" :value="server" :display="server || 'Not set'" :save="saveServer" :disabled="busy"
            :input-attrs="serverInputAttrs" />
          <ServerBuildCheck label="default server" :server="server" @notice="notice" />
          <InlineEdit label="Polling cadence" :value="pollSeconds" :display="pollSeconds ? `${pollSeconds} s` : 'Off (0 s)'"
            hint="Default: 5 seconds. Set to 0 to turn off automatic polling. You can still refresh chats manually."
            :input-attrs="{ type: 'number', min: 0, max: MAX_POLL_SECONDS, step: 1, required: true }" :save="saveCadence" :disabled="busy" />
          <details class="help">
            <summary>When is this server used?</summary>
            <p>Used for new chats and for read share codes that don’t name a share server. An existing chat keeps its own server.</p>
          </details>
        </section>
        <section class="panel stack" aria-labelledby="transport-heading">
          <h2 id="transport-heading">Transport</h2>
          <InlineEdit label="Module URL" :value="transport" :display="transport || 'Not set'" :save="saveTransport" :disabled="busy"
            :input-attrs="transportInputAttrs" />
          <!-- A loaded module's persistent settings live in this host; the app
               renders nothing inside it. The host element itself is parked out
               of sight whenever this screen is closed, so a module's mounted
               shadow tree survives screen switches. -->
          <div v-if="transport" ref="transportSettingsSlot" class="transport-settings-slot"></div>
          <details class="help">
            <summary>What loads from here?</summary>
            <p>Loading a module here runs third-party code that can see and carry every ddd request, reads and writes
              both. Enter a URL only if you trust it. The module installs itself; it loads on save and at each app
              start. Clearing the field stops future loads and asks the loaded module to uninstall — one that can’t
              keeps running until the page reloads.</p>
            <p>A loaded module may show its status in the top bar’s <code>&lt;ddd-transport&gt;</code> host (until one
              mounts, that host shows the saved URL’s host) and its settings in this panel’s
              <code>&lt;ddd-transport-settings&gt;</code> host, each in its own closed shadow root. Everything inside
              both is the transport’s. The README’s “Custom transport” section defines the module interface.</p>
            <p>To try one, load this app’s own demo: this origin’s <code>/demoCustomTransport.js</code>. It tags writes
              and shows its panel in the host.</p>
            <p>Reference implementation: <a href="https://github.com/kompact-io/subbit-xyz" target="_blank"
              rel="noopener">subbit</a> — its <code>docs/design/payer-widget.md</code> is the widget’s design.</p>
          </details>
        </section>
        <section class="panel stack" aria-labelledby="identity-heading">
          <h2 id="identity-heading">Identity</h2>
          <p class="muted">You can share this verifying key. It lets members recognize your identity across chats.</p>
          <p><code>{{ myId }}</code></p>
          <div class="actions">
            <IconButton icon="download" label="Download" aria-label="Download signing key" :disabled="busy" @click="confirmIdentity('download')" />
            <IconButton icon="trash" label="Delete" aria-label="Delete signing key" class="danger" :disabled="busy" @click="confirmIdentity('delete')" />
          </div>
          <dialog ref="identityDialog" class="panel action-dialog" :class="{ danger: identityAction === 'delete' }"
            aria-labelledby="identity-confirmation" aria-describedby="identity-warning" @cancel="busy && $event.preventDefault()">
            <div class="stack">
              <h2 id="identity-confirmation">
                {{ identityAction === "download" ? "Do you want to download your signing key?" : "Do you want to delete your signing key?" }}
              </h2>
              <p v-if="identityAction === 'download'" id="identity-warning">
                Keep this file private. Anyone with it can act as you.
              </p>
              <p v-else id="identity-warning">
                Only this device’s signing key is deleted. Chats stay. Import the key to use this identity again.
              </p>
              <p v-if="identityError" class="input-error" role="alert">{{ identityError }}</p>
              <div class="actions">
                <IconButton icon="dismiss" label="Cancel" autofocus :disabled="busy" @click="identityDialog.close()" />
                <IconButton v-if="identityAction === 'download'" icon="download" label="Download" aria-label="Download signing key"
                  class="primary" :disabled="busy" @click="applyIdentityAction" />
                <IconButton v-else icon="trash" label="Delete" aria-label="Delete signing key" class="danger"
                  :disabled="busy" @click="applyIdentityAction" />
              </div>
            </div>
          </dialog>
        </section>
        <section class="panel stack" aria-labelledby="build-heading">
          <h2 id="build-heading">Build</h2>
          <dl class="build-details">
            <dt>App version</dt><dd><code>{{ build.version }}</code></dd>
            <dt>Git revision</dt><dd><code>{{ build.ref }}</code></dd>
          </dl>
        </section>
      </template>
    </template>
  </main>

  <!-- The transport's settings host, parked out of sight: the watcher above
       moves this one element into Settings → Transport and back. A DOM move
       keeps a mounted module's shadow tree intact; Vue never re-creates it. -->
  <div ref="transportPark" hidden><ddd-transport-settings ref="transportSettings"></ddd-transport-settings></div>

  <div class="toast-region" role="status">
    <div v-if="toast" class="toast">
      <span>{{ toast }}</span><IconButton class="plain" icon="dismiss" label="Dismiss" aria-label="Dismiss notification" @click="toast = ''" />
    </div>
  </div>
</template>
