const $ = (s) => document.querySelector(s);
const video = $("video"),
  image = $("img"),
  status = $("#status");
const stories = document.querySelectorAll("[data-story]");
let ticket = location.hash.slice(1) || sessionStorage.studio;
history.replaceState(null, "", "/");
let failures = 0;
let socket, peer, attachment, state, pointer, timeout, live;
function send(type, props = {}) {
  if (socket.readyState === WebSocket.OPEN && state)
    socket.send(
      JSON.stringify({ type, epoch: state.epoch, attachment, ...props }),
    );
}
function cancel() {
  if (pointer != null) send("touch", { action: "cancel" });
  pointer = null;
}
function clearVideo() {
  cancel();
  clearTimeout(timeout);
  live = false;
  peer?.close();
  peer = null;
  video.srcObject = null;
  video.hidden = true;
}
function visibility() {
  if (document.hidden) clearVideo();
  send("visibility", { visible: !document.hidden });
}
function update(m) {
  if (state?.epoch !== m.epoch || !m.geometry) {
    clearVideo();
    image.hidden = true;
    $("#hint").hidden = false;
  }
  if (!m.owner) pointer = null;
  state = m;
  if (!live) status.textContent = m.geometry ? "Connecting…" : m.mode;
  $("#revision").textContent = m.story + " · " + m.revision.slice(0, 8);
  $("#role").textContent =
    (m.owner ? "Controller" : "Read-only observer") + " · " + m.label;
  $("#claim").textContent = m.owner ? "Release control" : "Take control";
  $("#claim").disabled = !(m.owner || m.available);
  $("#focus").disabled = !m.owner;
  $("#cached").hidden = !m.cached.length;
  $("#cached div").replaceChildren();
  for (const b of stories) {
    if (m.cached.includes(b.dataset.story)) {
      const saved = b.cloneNode(true);
      saved.disabled = !m.owner;
      saved.onclick = () => send("browse", { story: b.dataset.story });
      $("#cached div").append(saved);
    }
    b.disabled = !m.owner || ["Saving", "Restoring"].includes(m.mode);
    b.setAttribute("aria-current", b.dataset.story === m.story);
  }
}
async function connect(m) {
  clearVideo();
  attachment = m.attachment;
  if (!window.RTCPeerConnection || !video.requestVideoFrameCallback)
    return send("fallback");
  try {
    peer = new RTCPeerConnection({ iceServers: [] });
  } catch {
    return send("fallback");
  }
  const pc = peer;
  const revision = state.revision;
  const retry = () => {
    if (peer !== pc) return;
    clearVideo();
    status.textContent = "Reconnecting…";
    send(++failures >= 2 ? "fallback" : "retry");
  };
  timeout = setTimeout(retry, 10000);
  pc.onconnectionstatechange = () => {
    if (["failed", "disconnected"].includes(pc.connectionState)) retry();
  };
  pc.ontrack = (e) => {
    if (pc !== peer) return;
    video.srcObject = new MediaStream([e.track]);
    video.hidden = false;
    video.style.opacity = 0;
    video.requestVideoFrameCallback(() => {
      if (pc !== peer || m.epoch !== state.epoch || revision !== state.revision)
        return;
      const [, , width, height] = state.geometry;
      if (video.videoWidth !== width || video.videoHeight !== height)
        return retry();
      clearTimeout(timeout);
      image.hidden = $("#hint").hidden = true;
      video.style.opacity = 1;
      failures = 0;
      live = true;
      status.textContent = "Live";
    });
  };
  try {
    await pc.setRemoteDescription(m);
    await pc.setLocalDescription(await pc.createAnswer());
    if (pc === peer) send("answer", { sdp: pc.localDescription.sdp });
  } catch {
    retry();
  }
}
function open() {
  socket = new WebSocket("ws://" + location.host + "/session");
  socket.onopen = () => socket.send(ticket || "");
  socket.onmessage = (e) => {
    if (e.data instanceof Blob) {
      URL.revokeObjectURL(image.src);
      image.src = URL.createObjectURL(
        new Blob([e.data], { type: "image/png" }),
      );
      image.hidden = false;
      $("#hint").hidden = true;
      return;
    }
    const m = JSON.parse(e.data);
    if (m.type === "paired") ticket = sessionStorage.studio = m.token;
    if (m.type === "state") {
      const first = !state;
      update(m);
      if (first && document.hidden) visibility();
    }
    if (
      m.type === "offer" &&
      !document.hidden &&
      state?.epoch === m.epoch &&
      state.revision === m.revision
    )
      connect(m);
  };
  socket.onclose = (e) => {
    clearVideo();
    state = null;
    image.hidden = true;
    document.querySelectorAll("button").forEach((b) => (b.disabled = true));
    $("#role").textContent = "Disconnected";
    status.textContent =
      e.code === 4001 ? "Pair again from the Mac menu" : "Reconnecting…";
    if (e.code !== 4001) setTimeout(open, 1500);
  };
}
$("#claim").onclick = () => send(state.owner ? "release" : "claim");
$("#focus").onclick = () => send("focus");
stories.forEach(
  (b) => (b.onclick = () => send("story", { story: b.dataset.story })),
);
document.addEventListener("visibilitychange", visibility);
window.addEventListener("blur", cancel);
video.onlostpointercapture = video.onpointercancel = cancel;
for (const action of ["down", "move", "up"]) {
  video["onpointer" + action] = (e) => {
    if (!live || !state.owner) return;
    if (action === "down" && pointer == null) {
      pointer = e.pointerId;
      video.setPointerCapture(pointer);
      video.focus();
    }
    if (pointer !== e.pointerId) return;
    const r = video.getBoundingClientRect();
    const clamp = (n) => Math.max(0, Math.min(1, n));
    send("touch", {
      action,
      x: clamp((e.clientX - r.left) / r.width),
      y: clamp((e.clientY - r.top) / r.height),
    });
    if (action === "up") pointer = null;
  };
}
video.onkeydown = (e) => {
  if (!live || !state.owner || e.metaKey || e.altKey || e.ctrlKey) return;
  const keys = [
    "Enter",
    "Escape",
    "Backspace",
    "Tab",
    "Space",
    "Minus",
    "Equal",
    "BracketLeft",
    "BracketRight",
    "Backslash",
    "",
    "Semicolon",
    "Quote",
    "Backquote",
    "Comma",
    "Period",
    "Slash",
  ];
  const usage = /^Key[A-Z]$/.test(e.code)
    ? e.code.charCodeAt(3) - 61
    : /^Digit\d$/.test(e.code)
      ? 30 + "1234567890".indexOf(e.code[5])
      : keys.includes(e.code)
        ? 40 + keys.indexOf(e.code)
        : null;
  if (usage) {
    e.preventDefault();
    send("key", { usage, shift: e.shiftKey });
  }
};
open();
