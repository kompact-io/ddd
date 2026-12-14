<script setup>
import { computed, nextTick, onMounted, onUnmounted, provide, ref, shallowRef, watch } from "vue";
import AppIcon from "./AppIcon.vue";
import IconButton from "./IconButton.vue";
import InlineEdit from "./InlineEdit.vue";
import ReadCode from "./ReadCode.vue";
import ShareCode from "./ShareCode.vue";
import { chatRows } from "./chat-list.js";
import { badResponse, client, ContactInputError, DEFAULT_POLL_SECONDS, MAX_POLL_SECONDS, NAME_LIMIT, SIGNING_KEY_LENGTH } from "./ddd.js";
import { eventLabels, eventsJsonl, EVENT_LIMIT, pollEvents } from "./events.js";
import { render } from "./markdown.js";
import { availableRoute, routeFromHash, routeHash } from "./routes.js";
import { serverUrl } from "./server.js";
import "./style.css";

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
const exchangeChats = computed(() => activeChats.value.filter((c) => c.writable));
const open = computed(() => chats.value.find((c) => c.key === key.value));
const drafts = ref({});
const names = ref({});
const events = ref([]);
const myId = ref("");
const server = ref("");
const serverInputAttrs = { inputmode: "url", spellcheck: false, autocapitalize: "off", autocomplete: "off", placeholder: "https://ddd.example" };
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
    ready.value = true;
  } catch {
    fatal.value = true;
  }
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
const cameraError = ref("");
const contactId = computed(() => route.value.contactId);
const contactFrom = computed(() => route.value.from);
const nickname = ref("");
const contactIdentity = ref("");
const contactError = ref(null);
const contactChats = computed(() => chatRows(chats.value.filter((chat) => chat.members.some((member) => member.id === contactId.value))));
const expectedId = computed(() => route.value.withId);
const chatName = ref("");
const newServerInput = ref("");
const newServerField = ref(null);
const editNewServer = ref(false);
const usableDefault = computed(() => {
  try { return serverUrl(server.value); }
  catch { return ""; }
});
const showNewServer = computed(() => editNewServer.value || !usableDefault.value);
const joinName = ref("");
const inviterId = ref("");
const shareServer = ref("");
const includeRoster = ref(false);
const checkedCode = shallowRef(null);
const selectedRoster = ref([]);
const publishedCode = ref(null);
const introOffer = ref(null);
const shownCode = computed(() => publishedCode.value?.key === key.value
  && publishedCode.value?.reply === (inviteMode.value === "return") ? publishedCode.value.code : "");
const inviteMode = computed(() => route.value.invite);
const inviteHeading = ref();
const inviteInputRevision = ref(0);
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
      : page("New chat", "chat options", "chat-options");
    case "join": return page("Join a chat", "chat options", "chat-options");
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
  checkedCode.value = null;
  selectedRoster.value = [];
}
function applyRoute(next) {
  route.value = next;
  const { view } = next;
  clearCodeError();
  shareServer.value = "";
  includeRoster.value = false;
  inviterId.value = "";
  introOffer.value = null;
  if (publishedCode.value?.key !== next.key) publishedCode.value = null;
  restoreError.value = "";
  confirmClear.value = false;
  identityError.value = "";
  if (view === "new") {
    newServerInput.value = server.value;
    editNewServer.value = false;
  }
  if (view === "new-contact") {
    nickname.value = contactIdentity.value = "";
    contactError.value = null;
  }
  nextTick(() => (next.invite ? inviteHeading : heading).value?.focus({ preventScroll: view === "join" }));
}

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
function exchange(k, invite = "add", withId = null) {
  if (exchangeChats.value.some((chat) => chat.key === k)) go("chat-settings", k, { invite, withId });
}
function changeNewServer() {
  newServerInput.value = usableDefault.value;
  editNewServer.value = true;
  nextTick(() => newServerField.value?.focus());
}

async function cameraUnavailable() {
  cameraError.value = "The camera couldn’t open. Check your browser permissions or paste the code instead.";
  await record("camera");
}
const codeErrors = {
  "not a read share code": "This isn’t a DDD read share code. Check that you’ve pasted all of it.",
  "not a chat invite": "These bytes aren’t a chat invitation. Ask for a new invite.",
  "not a chat certificate": "These bytes aren’t a chat certificate. Ask for a new reply.",
  "the chat certificate doesn't check": "This certificate failed verification for this chat. It wasn’t used.",
  "an invite for another chat": "This invitation is for a different chat.",
  "That is your own invite.": "That’s your own invite. Scan or paste another member’s instead.",
  "That is your own reply.": "That’s your own reply. Scan or paste another member’s instead.",
  "the identity doesn't match": "This code doesn’t match the selected contact. No member was added.",
  "this author already has a different identity": "This chat already knows that author under another identity. No binding was changed.",
  "Enter the share server.": "Enter the share server URL with this code, or set a default in Settings.",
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
  try { chosen = showNewServer.value ? serverUrl(newServerInput.value) : usableDefault.value; }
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
  if (k && chats.value.some((c) => c.key === k)) exchange(k, "add", withId);
}

function codeError(e) {
  const message = e?.message ?? String(e);
  fieldError.value = Object.hasOwn(codeErrors, message) ? codeErrors[message]
    : badResponse(e) ? "This share failed verification. It wasn’t used."
      : message.startsWith("This page needs an HTTPS") || message.startsWith("Use an HTTP") || message.startsWith("Enter a full server")
        ? "This code doesn’t use a server URL this browser can access. Ask the member for an HTTPS server."
        : "Couldn’t use this code on this device.";
  return record("rejected");
}

async function readCode(text) {
  if (busy.value || !text) return;
  const adding = screen.value === "chat-settings";
  if (!adding && screen.value !== "join") return;
  if (adding && (!open.value?.writable || open.value.archived)) return;
  clearCodeError();
  busy.value = true;
  try {
    checkedCode.value = adding
      ? await ddd.previewReply(key.value, text, shareServer.value, expectedId.value)
      : await ddd.previewInvite(text, shareServer.value, inviterId.value || undefined);
    if (!checkedCode.value) notice("This share is unavailable. Ask for a fresh code.");
    if (checkedCode.value?.badRoster) await record("rejected");
  } catch (e) {
    await codeError(e);
  } finally {
    busy.value = false;
  }
}

async function acceptCode() {
  const offer = checkedCode.value;
  if (!offer || busy.value) return;
  let joined;
  busy.value = true;
  try {
    if (offer.invite) {
      joined = await ddd.acceptInvite(offer, joinName.value.trim() || "Untitled chat", selectedRoster.value);
      publishedCode.value = { key: joined.key, reply: true, code: joined.reply };
      notice(joined.skipped ? "Joined; conflicting roster entries were ignored." : "Joined. Show your reply code back.");
      joinName.value = "";
      await record("joined");
    } else {
      const added = await ddd.acceptMember(key.value, offer, expectedId.value);
      notice(added ? "Member added on this device." : "This member is already in this chat.");
      if (added) await record("added");
      introOffer.value = offer;
      inviteInputRevision.value++;
    }
    clearCodeError();
    await updateViews();
  } catch (e) {
    await codeError(e);
  } finally {
    busy.value = false;
  }
  if (joined) exchange(joined.key, "return");
  pollAll();
}

async function publishCode() {
  const k = key.value;
  const reply = inviteMode.value === "return";
  busy.value = true;
  try {
    const code = await ddd.publishCode(k, shareServer.value, { roster: includeRoster.value, reply });
    publishedCode.value = { key: k, reply, code };
    notice("Code published. Share it privately.");
  } catch (e) {
    await codeError(e);
  } finally {
    busy.value = false;
  }
}

async function acceptIntro(intro) {
  busy.value = true;
  try {
    if (await ddd.acceptMember(key.value, { ...intro, ownId: myId.value })) await record("added");
    notice("Member accepted on this device.");
    await updateViews();
  } catch {
    notice("Couldn’t accept this introduction. Check whether the author already has a different identity.");
    await record("rejected");
  } finally {
    busy.value = false;
  }
  pollAll();
}

async function publishIntro(author) {
  if (busy.value || sending.value[key.value]) return;
  busy.value = true;
  try {
    await ddd.introduce(key.value, author);
    if (introOffer.value?.author === author) introOffer.value = null;
    notice("Introduction published. Other members can choose to accept it.");
    await record("published");
    await updateViews();
  } catch {
    notice("Couldn’t publish the introduction.");
    await record("sendFailed");
  } finally {
    busy.value = false;
  }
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
        <p>Members exchange codes to share the chat secret and verify who they’re talking to. Their apps check each other’s refs for new messages, then download and decrypt the message blobs on their devices. Share chat codes privately.</p>
      </section>
    </template>
    <p v-else-if="fatal" class="banner bad" role="alert">DDD couldn’t open local storage. Check that this browser allows site storage and reload.</p>
    <p v-else-if="!ready" class="muted" role="status">Opening local storage…</p>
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
          <small class="chat-updated">
            <span>Last updated</span>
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
            <IconButton class="plain" icon="archive" label="Archived" :disabled="busy" @click="go('archived')" />
            <IconButton class="primary" icon="plus" label="New" aria-label="New chat"
              :disabled="busy" @click="go('chat-options')" />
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
          <p v-if="expectedId">Exchange with <strong>{{ label(expectedId) }}</strong></p>
          <label for="chat-name">Chat name <small>(only on this device)</small></label>
          <input id="chat-name" v-model="chatName" :maxlength="NAME_LIMIT" placeholder="e.g. Weekend plans" />
          <div v-if="showNewServer" class="stack">
            <label for="new-server">Server</label>
            <input id="new-server" ref="newServerField" v-model="newServerInput" inputmode="url" spellcheck="false" autocapitalize="off" autocomplete="off"
              placeholder="https://ddd.example" :aria-invalid="!!fieldError" :aria-describedby="fieldError ? 'new-server-error' : undefined"
              @input="fieldError = ''" />
            <span v-if="fieldError" id="new-server-error" class="input-error" role="alert">{{ fieldError }}</span>
            <details class="help">
              <summary>Which server should I use?</summary>
              <p>Enter the URL of a DDD server you can reach. This app doesn’t provide one. Creating the chat saves that server as your default.</p>
            </details>
          </div>
          <div v-else class="server-line">
            <small>{{ usableDefault }}</small>
            <IconButton class="plain" icon="edit" label="Change" aria-label="Change server" @click="changeNewServer" />
          </div>
          <IconButton type="submit" class="primary" icon="plus" :label="busy ? 'Starting…' : 'Create'" :aria-busy="busy" :disabled="busy" />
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
        <section class="panel stack">
          <label for="join-name">Chat name <small>(optional, only on this device)</small></label>
          <input id="join-name" v-model="joinName" :maxlength="NAME_LIMIT" :disabled="busy" placeholder="e.g. Weekend plans" />
          <p v-if="cameraError" class="input-error" role="alert">{{ cameraError }}</p>
          <label for="join-share-server">Share server <small>(if the code doesn’t say)</small></label>
          <input id="join-share-server" v-model.trim="shareServer" v-bind="serverInputAttrs" :disabled="busy" :placeholder="usableDefault || 'https://ddd.example'" @input="clearCodeError" />
          <label for="inviter-id">Expected inviter <small>(if known)</small></label>
          <select id="inviter-id" v-model="inviterId" :disabled="busy" @change="clearCodeError">
            <option value="">No contact selected</option>
            <option v-for="id in contacts" :key="id" :value="id">{{ label(id) }}</option>
          </select>
          <ReadCode action="Check invite" :busy="busy" :error="fieldError" @submit="readCode" @clear="clearCodeError" @camera="cameraUnavailable" />
          <template v-if="checkedCode">
            <p>Invited by <strong>{{ label(checkedCode.inviter.id) }}</strong>. Chat server: {{ checkedCode.chatServer }}.</p>
            <small>Verifying identity: <code>{{ checkedCode.inviter.id }}</code></small>
            <p v-if="checkedCode.badRoster" class="input-error" role="alert">Some optional roster entries failed verification and were ignored.</p>
            <fieldset v-if="checkedCode.roster.length">
              <legend>Optional members to accept</legend>
              <label v-for="m in checkedCode.roster" :key="m.author" class="actions">
                <input v-model="selectedRoster" type="checkbox" :value="m.author" :disabled="busy" /> {{ label(m.id) }}
              </label>
            </fieldset>
            <IconButton icon="join" label="Accept invite and publish reply" :disabled="busy" @click="acceptCode" />
          </template>
        </section>
      </template>

      <template v-else-if="screen === 'chat' && open">
        <p v-if="open.archived" class="banner muted">Archived on this device.</p>
        <p v-if="badMembers(open).length" class="banner bad" role="alert">
          Verification failed for {{ badMembers(open).map((m) => label(m.id)).join(", ") }}. Data that failed checks was ignored.
        </p>
        <p v-if="failures[key]?.bad" class="banner bad" role="alert">A server response failed verification. It was ignored.</p>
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
                  Introduced <strong>{{ label(e.intro.id) }}</strong>.
                  <IconButton v-if="open.writable && !open.archived && e.intro.certificate && e.intro.author !== key && !open.members.some((m) => m.author === e.intro.author)"
                    icon="plus" label="Accept introduction" :disabled="busy" @click="acceptIntro(e.intro)" />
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
          <div class="actions composer-actions">
            <details class="help">
              <summary>Formatting and shortcut</summary>
              <p>Use Markdown to format your message. Press Ctrl/⌘ + Enter to send.</p>
            </details>
            <IconButton type="submit" class="primary" icon="send" :label="sending[key] ? 'Publishing…' : 'Send'"
              :aria-busy="!!sending[key]" :disabled="!open.writable || !draft.trim() || sending[key]" />
          </div>
        </form>
      </template>

      <template v-else-if="screen === 'chat-settings' && open">
        <section class="panel">
          <InlineEdit :key="key" label="Chat name" :value="open.name" hint="Only on this device."
            :input-attrs="{ maxlength: NAME_LIMIT, required: true }" :save="saveChatName" :disabled="busy" />
        </section>
        <section class="panel">
          <InlineEdit :key="key" label="Server" :value="open.server" :input-attrs="serverInputAttrs"
            hint="Other members must use the same server. Changing this URL doesn’t move messages or update other devices."
            :save="saveChatServer" :disabled="busy || sending[key]" />
        </section>
        <p v-if="failures[key]?.bad" class="banner bad" role="alert">A server response failed verification. It was ignored.</p>
        <section class="panel stack">
          <h2>Members</h2>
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
            <p>You and the members you accepted. There’s no server roster. To exclude someone, start a new chat and exchange new codes.</p>
          </details>
        </section>
        <section class="panel stack">
          <h2 ref="inviteHeading" tabindex="-1">{{ inviteMode === "return" ? "Reply" : "Invite" }}</h2>
          <p v-if="open.archived">Restore this chat to invite members.</p>
          <p v-else-if="!open.writable">Inviting requires the chat’s original signing key.</p>
          <template v-else>
            <p v-if="inviteMode === 'return'">Show your reply code back to the person who invited you.</p>
            <p v-if="expectedId">Contact: <strong>{{ label(expectedId) }}</strong></p>
            <label for="share-server">Share server <small>(optional)</small></label>
            <input id="share-server" v-model.trim="shareServer" v-bind="serverInputAttrs" :disabled="busy" :placeholder="open.server" @input="clearCodeError" />
            <label v-if="inviteMode !== 'return'" class="actions">
              <input v-model="includeRoster" type="checkbox" :disabled="busy" /> Include my current roster
            </label>
            <IconButton icon="qr" :label="inviteMode === 'return' ? 'Publish reply code' : 'Publish invite code'" :disabled="busy" @click="publishCode" />
            <button type="button" class="plain" :disabled="busy" @click="exchange(key, inviteMode === 'return' ? 'add' : 'return')">
              {{ inviteMode === 'return' ? "Invite or accept a reply" : "Switch to publishing a reply" }}
            </button>
            <ShareCode v-if="shownCode" :key="shownCode" :value="shownCode" :label="inviteMode === 'return' ? 'Reply code' : 'Invite code'" @event="record" @notice="notice">
              <p v-if="inviteMode !== 'return'" class="muted">Share privately. Anyone who opens the invitation gets read access to the chat.</p>
            </ShareCode>
            <template v-if="inviteMode !== 'return'">
              <p v-if="cameraError" class="input-error" role="alert">{{ cameraError }}</p>
              <ReadCode :key="`${currentHash}:${inviteInputRevision}`" title="Their reply code" action="Check reply" :busy="busy" :error="fieldError"
                @submit="readCode" @clear="clearCodeError" @camera="cameraUnavailable" />
              <template v-if="checkedCode">
                <p>Reply from <strong>{{ label(checkedCode.id) }}</strong>.</p>
                <small>Verifying identity: <code>{{ checkedCode.id }}</code></small>
              </template>
              <IconButton v-if="checkedCode" icon="plus" label="Accept reply" :disabled="busy" @click="acceptCode" />
              <IconButton v-if="introOffer" icon="send" :label="`Introduce ${label(introOffer.id)} to this chat`" :disabled="busy || sending[key]" @click="publishIntro(introOffer.author)" />
            </template>
            <p v-else-if="fieldError" class="input-error" role="alert">{{ fieldError }}</p>
          </template>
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
        <details class="help">
          <summary>What’s recorded here?</summary>
          <p>This device keeps the latest {{ EVENT_LIMIT }} actions, refresh problems, and verification events. The download contains only their timestamps and event codes, never messages, chat codes, URLs, keys, or raw errors.</p>
        </details>
        <IconButton v-if="events.length && !confirmClear" icon="trash" label="Clear" aria-label="Clear history on this device" @click="confirmClear = true" />
        <div v-if="confirmClear" class="actions">
          <IconButton class="danger" icon="trash" label="Clear" aria-label="Clear history on this device" :disabled="busy" @click="clearEvents" />
          <IconButton icon="dismiss" label="Cancel" :disabled="busy" @click="confirmClear = false; fieldError = ''" />
        </div>
        <p v-if="fieldError" class="input-error" role="alert">{{ fieldError }}</p>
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
          <details class="help">
            <summary>When is this server used?</summary>
            <p>Used for new chats and for read share codes that don’t name a share server. An existing chat keeps its own server.</p>
          </details>
          <InlineEdit label="Polling cadence" :value="pollSeconds" :display="pollSeconds ? `${pollSeconds} s` : 'Off (0 s)'"
            hint="Default: 5 seconds. Set to 0 to turn off automatic polling. You can still refresh chats manually."
            :input-attrs="{ type: 'number', min: 0, max: MAX_POLL_SECONDS, step: 1, required: true }" :save="saveCadence" :disabled="busy" />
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

  <div class="toast-region" role="status">
    <div v-if="toast" class="toast">
      <span>{{ toast }}</span><IconButton class="plain" icon="dismiss" label="Dismiss" aria-label="Dismiss notification" @click="toast = ''" />
    </div>
  </div>
</template>
