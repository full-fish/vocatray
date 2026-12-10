// 바탕화면 단어 창 — 클릭하면 외웠어요, 끌면 옮기기, 마우스를 0.3초 올려 두면 숨긴 내용이 펼쳐진다.
// 창 크기는 내용에 맞춘다: 그릴 때마다 크기를 재서 알려 주면 Rust(desk.rs)가 크기와 위치를 맞춘다.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "./theme";
import { $, renderWord, type Word } from "./word";

type DeskPayload = { word: Word | null; mode: "word" | "meaning" | "all" };

/** 마우스를 이만큼 올려 두어야 펼친다 — 지나가기만 해서는 펼치지 않게 (트레이 호버와 같다) */
const EXPAND_DELAY = 300;
/** 외웠어요 뒤 이 시간 안의 클릭은 무시한다 — 빠른 두 번 클릭에 보지도 않은 단어까지 넘어가지 않게 ([◀]는 한 단계만 돌아간다) */
const CLICK_GUARD = 500;
/** 누른 채 이만큼 넘게 움직이면 클릭이 아니라 끌기 */
const DRAG_THRESHOLD = 4;

const desk = $("desk");
const entry = $("entry");
const done = $("done");
const body = document.body;

let shown: string | null | undefined; // 지금 보이는 단어 (null: 다 외움, undefined: 아직 안 그림)
let inside = false; // 마우스가 창 위에 있다
let armed = true; // 이번에 들어온 뒤로 새 단어가 오지 않았다 — 펼쳐도 된다
let timer = 0;
let press: { x: number; y: number } | null = null;
let dragging = false;
let dragStarted: Promise<unknown> = Promise.resolve();
let memorizedAt = 0;

// 숨긴 창에서는 타이머, 애니메이션 프레임이 멈출 수 있어서 기다리지 않고 바로 잰다 (main.ts와 같다)
function fit() {
  const { width, height } = desk.getBoundingClientRect();
  invoke("fit_desk", { width: Math.ceil(width), height: Math.ceil(height) });
}

function setExpanded(on: boolean) {
  if (on === ("expanded" in body.dataset)) return;
  if (on) body.dataset.expanded = "";
  else delete body.dataset.expanded;
  fit();
}

function render(p: DeskPayload) {
  body.dataset.show = p.mode;
  entry.hidden = p.word === null;
  done.hidden = p.word !== null;
  if (p.word) renderWord(p.word);
  const word = p.word?.word ?? null;
  if (word !== shown) {
    // 새 단어는 접힌 채로 — 마우스가 창 위에 있었다면 나갔다 들어와야 펼친다 (혼자 떠올려 볼 틈을 준다)
    shown = word;
    clearTimeout(timer);
    delete body.dataset.expanded;
    armed = !inside;
  }
  fit();
}

const root = document.documentElement;
let crossings = 0; // 마우스가 드나들 때마다 늘린다 — 나갔는지 확인하는 사이 다시 들어왔으면 그 확인은 버린다
root.addEventListener("mouseenter", () => {
  crossings++;
  // 나간 게 아니었다 (아래 mouseleave 참고) — 나갔다 들어온 것으로 치지 않는다
  if (inside) return;
  inside = true;
  armed = true;
  clearTimeout(timer);
  timer = window.setTimeout(() => inside && armed && !press && setExpanded(true), EXPAND_DELAY);
});
// 펼칠 때 창이 위로 커지는 동안 커서가 몇 ms 창 밖에 걸려 mouseleave가 나기도 한다. 그걸 믿고 접으면
// 창이 다시 커서 밑으로 와서 또 펼치고, 또 접히기를 되풀이했다 → 실제 커서가 창 밖인지 Rust에 묻고 접는다.
// 창 안이면 (다른 창이 바탕화면 창을 덮어 그 위로 간 경우일 수도 있다) 다시 들어오거나 창 밖으로 나갈 때까지 지켜본다.
root.addEventListener("mouseleave", async () => {
  const turn = ++crossings;
  while (await invoke<boolean>("desk_cursor_inside")) {
    await new Promise((resolve) => setTimeout(resolve, 200));
    if (turn !== crossings) return;
  }
  if (turn !== crossings) return;
  inside = false;
  armed = true;
  clearTimeout(timer);
  setExpanded(false);
});

// 클릭과 끌기 — 누르는 동안 마우스를 붙잡아 창 밖으로 나가도 이벤트를 받는다.
// 끌기는 Rust가 실제 커서를 읽어 창을 옮기고, 놓으면 그 자리를 저장한다.
// 끝은 시작이 처리된 뒤에 보낸다 — 순서가 바뀌면 Rust가 계속 끄는 중으로 알고 크기를 안 맞춘다
async function endDrag() {
  dragging = false;
  await dragStarted;
  await invoke("desk_drag_end");
  fit();
}

// 손을 뗐다는 신호 없이 붙잡기가 풀렸다 (누른 채 다른 창으로 넘어감, 다른 버튼을 겹쳐 누름) — 클릭으로 치지 않고 끌기만 끝낸다.
// 안 그러면 버튼을 누르지 않았는데도 창이 마우스를 따라온다.
function release() {
  press = null;
  if (dragging) void endDrag();
}

body.addEventListener("pointerdown", (e) => {
  if (e.button !== 0) return;
  body.setPointerCapture(e.pointerId);
  press = { x: e.screenX, y: e.screenY };
  dragging = false;
  clearTimeout(timer);
});
body.addEventListener("pointermove", (e) => {
  if (!press) return;
  if ((e.buttons & 1) === 0) return release();
  if (!dragging && Math.hypot(e.screenX - press.x, e.screenY - press.y) > DRAG_THRESHOLD) {
    dragging = true;
    dragStarted = invoke("desk_drag_start");
  }
  if (dragging) invoke("desk_drag_to");
});
body.addEventListener("pointerup", (e) => {
  if (e.button !== 0 || !press) return;
  press = null;
  if (dragging) return void endDrag();
  if (shown === null || Date.now() - memorizedAt < CLICK_GUARD) return;
  memorizedAt = Date.now();
  invoke("desk_memorize");
});
body.addEventListener("pointercancel", release);
body.addEventListener("lostpointercapture", release);

invoke<DeskPayload>("desk_word").then(render);
listen<DeskPayload>("desk", ({ payload }) => render(payload));
