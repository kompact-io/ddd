<script setup>
import { computed, onUnmounted, ref, watch } from "vue";
import qrcode from "qrcode-generator";
import Scan from "./Scan.vue";
import { client } from "./ddd.js";
import { render } from "./markdown.js";

const ddd = client();
const chats = ref([]);
const key = ref(null); // the chat open, or null: the list
const open = computed(() => chats.value.find((c) => c.key === key.value));
const settings = ref(false);
const myId = ref("");
const server = ref("");
const failed = ref({}); // per chat, the last poll's members that couldn't be read
const error = ref(""); // the last action's

// Other tabs change the same chats: reload when they say so.
const channel = new BroadcastChannel("ddd");
channel.onmessage = () => reload();
const reload = async () => (chats.value = await ddd.chats());
async function act(f) {
  error.value = "";
  try {
    return await f();
  } catch (e) {
    error.value = e.message;
  } finally {
    await reload();
    channel.postMessage("changed");
  }
}

// A member, by their identity's verifying key (the same in every chat).
const short = (id) => id.slice(0, 8);
function who(chat, author) {
  if (author === null) return "you";
  const m = chat.members.find((m) => m.author === author);
  return m ? short(m.id) : "the server";
}
const when = (time) => new Date(time * 1000).toLocaleString();

async function pollAll() {
  for (const c of chats.value) failed.value[c.key] = await ddd.poll(c.key).catch((e) => [{ author: null, error: e.message }]);
  await reload();
  channel.postMessage("changed");
}
const timer = setInterval(pollAll, 10000);
onUnmounted(() => clearInterval(timer));
(async () => {
  [myId.value, server.value] = [await ddd.id(), await ddd.server()];
  await reload();
  pollAll();
})();

const name = ref("");
const pasted = ref("");
const scanning = ref(false);
const showSetup = ref(false);
async function start() {
  key.value = await act(() => ddd.start(name.value || "chat", server.value));
  showSetup.value = true;
}
// A setup scanned or pasted: a member added, or a chat joined (then show
// yours back).
async function scan(text) {
  scanning.value = false;
  const k = await act(() => ddd.scan(text, name.value));
  if (!k) return;
  showSetup.value = k !== key.value;
  key.value = k;
  pasted.value = "";
  act(() => ddd.poll(k));
}

const text = ref("");
const sending = ref(false);
async function send() {
  const [k, t] = [key.value, text.value];
  sending.value = true;
  await act(async () => {
    await ddd.send(k, t);
    if (key.value === k) text.value = "";
  });
  sending.value = false;
}

async function remove() {
  if (!confirm("Delete this chat and its messages here? You can't rejoin without a member's setup.")) return;
  await act(() => ddd.remove(key.value));
  key.value = null;
}

const qr = computed(() => {
  const q = qrcode(0, "M");
  q.addData(open.value?.setup ?? "");
  q.make();
  return q.createDataURL(6, 2);
});

// Each view starts clean.
watch([key, settings], () => {
  scanning.value = false;
  error.value = pasted.value = name.value = text.value = "";
  if (!open.value?.members.length) showSetup.value = true;
});
</script>

<template>
  <header>
    <button v-if="key || settings" @click="(key = null), (settings = false)">←</button>
    <h1>{{ settings ? "Settings" : open ? open.name : "DDD" }}</h1>
    <button v-if="!settings && !key" @click="settings = true">Settings</button>
  </header>

  <main v-if="settings">
    <label>Server for new chats <input v-model="server" @change="ddd.setServer(server)" placeholder="https://…" /></label>
    <p>Your identity: <code>{{ myId }}</code></p>
    <p class="small">Members know you by it, in every chat; it shows as <code>{{ short(myId) }}</code>.</p>
  </main>

  <main v-else-if="open">
    <p v-for="m in open.members.filter((m) => open.status[m.author]?.bad)" :key="m.author" class="bad">
      Bad data from {{ short(m.id) }}, ignored: it was forged or altered ({{ open.status[m.author].bad }}).
    </p>
    <p class="small">
      Members: you
      <span v-for="m in open.members" :key="m.author">
        · <b :title="m.id">{{ short(m.id) }}</b>
        <i v-if="open.status[m.author]?.note">({{ open.status[m.author].note }})</i>
      </span>
      <span v-for="f in failed[open.key] ?? []" :key="f.author"> · couldn't read {{ who(open, f.author) }}: {{ f.error }}</span>
    </p>
    <ul class="log">
      <li v-for="(e, i) in open.log" :key="i" :class="{ note: e.note, mine: e.from === null }">
        <template v-if="e.note">{{ who(open, e.from) }}: {{ e.text }}</template>
        <template v-else>
          <small><b>{{ who(open, e.from) }}</b> {{ when(e.time) }}</small>
          <div v-html="render(e.text)"></div>
        </template>
      </li>
    </ul>
    <form @submit.prevent="send">
      <textarea v-model="text" rows="3" placeholder="Message (Markdown); Ctrl+Enter sends" @keydown.ctrl.enter="send" @keydown.meta.enter="send"></textarea>
      <button :disabled="!text || sending">{{ sending ? "Sending…" : "Send" }}</button>
      <button type="button" @click="pollAll">Refresh</button>
    </form>
    <p v-if="error" class="bad">{{ error }}</p>
    <details :open="showSetup" @toggle="showSetup = $event.target.open">
      <summary>Your setup: show it to a new member</summary>
      <img :src="qr" alt="your setup as a QR code" class="qr" />
      <p><code>{{ open.setup }}</code></p>
      <p class="small">It holds the chat's seed: anyone who has it can read the chat. Show it only to members.</p>
    </details>
    <details>
      <summary>Add a member: scan or paste their setup</summary>
      <Scan v-if="scanning" @result="scan" @error="(e) => (error = e.message ?? String(e))" />
      <button @click="scanning = !scanning">{{ scanning ? "Stop" : "Scan QR code" }}</button>
      <form @submit.prevent="scan(pasted)">
        <input v-model="pasted" placeholder="or paste a setup (ddd:v1:chat:…)" />
        <button :disabled="!pasted">Add</button>
      </form>
    </details>
    <p class="small">Server: {{ open.server }} · <button @click="remove">Delete chat</button></p>
  </main>

  <main v-else>
    <ul class="chats">
      <li v-for="c in chats" :key="c.key" @click="key = c.key">
        <b>{{ c.name }}</b>
        <span v-if="c.members.some((m) => c.status[m.author]?.bad)" class="bad">bad data</span>
        <br />
        <small>{{ c.members.length ? c.members.map((m) => short(m.id)).join(", ") : "no members yet" }} · {{ c.log.filter((e) => !e.note).length }} messages</small>
      </li>
    </ul>
    <input v-model="name" placeholder="Chat name (here only)" />
    <p><button @click="start">Start a chat</button> on {{ server }}</p>
    <p>Or join one: scan or paste a member's setup, then show them yours.</p>
    <Scan v-if="scanning" @result="scan" @error="(e) => (error = e.message ?? String(e))" />
    <button @click="scanning = !scanning">{{ scanning ? "Stop" : "Scan QR code" }}</button>
    <form @submit.prevent="scan(pasted)">
      <input v-model="pasted" placeholder="or paste a setup (ddd:v1:chat:…)" />
      <button :disabled="!pasted">Join</button>
    </form>
    <p v-if="error" class="bad">{{ error }}</p>
  </main>
</template>

<style>
body { font-family: system-ui, sans-serif; margin: 0; }
header { display: flex; align-items: center; gap: 0.5rem; padding: 0.5rem 1rem; background: #1e293b; color: #fff; }
header h1 { margin: 0; font-size: 1.2rem; flex: 1; }
header button { background: none; color: #fff; border: 0; }
main { padding: 1rem; max-width: 40rem; margin: auto; }
.qr { width: 100%; max-width: 320px; image-rendering: pixelated; }
textarea, input { width: 100%; box-sizing: border-box; font: inherit; padding: 0.5rem; margin-bottom: 0.5rem; }
button { font: inherit; padding: 0.4rem 0.8rem; margin: 0.2rem 0.2rem 0.2rem 0; }
code { word-break: break-all; }
ul { list-style: none; padding: 0; }
.chats li { padding: 0.5rem 0; border-bottom: 1px solid #e2e8f0; cursor: pointer; }
.log li { padding: 0.3rem 0; }
.log li.mine { padding-left: 1.5rem; }
.log li p { margin: 0.2rem 0; }
.note, .small { color: #64748b; font-size: 0.85rem; }
.note { font-style: italic; }
.bad { color: #fff; background: #b91c1c; padding: 0.4rem 0.6rem; border-radius: 4px; font-weight: bold; }
</style>
