# UX-CONTEXT-MENU-PLAYER：播放畫面的右鍵選單

需求：REQ-UX-076，共通規則 REQ-UX-073（`docs/requirements/ux-flow.md`）。issue #371。腳本動作見 lead 決定 121（`handoff/KICKOFF-lead.md`）。

本功能是 REQ-UX-052 的例外。使用者指定要有右鍵選單（`handoff/USER-CONTEXT-MENU.md`）。網頁版的右鍵是瀏覽器本身的選單。

選單元件、版面、尺寸、操作與 log 都照 `docs/design/UX-CONTEXT-MENU-BROWSE.md`（第 3 節到第 6 節）。本文件只寫播放畫面不同的部分。元件沒有改，選片畫面的行為不變。

## 1. 範圍

| 位置 | `at=` | 項目（代號） |
|---|---|---|
| 影片畫面（視窗模式與全螢幕） | `player` | `pause`、`tracks`、`fullscreen`、`back` |

下列位置按右鍵不開選單，也不做其他事：

- 控制列（含進度條、按鈕、控制列的空白）。
- 返回按鈕（選片視窗內播放時）。
- 「跳過片頭」按鈕、下一集的倒數、選集面板、「還在看嗎」的提示。

下列狀態不開選單。選單開著時進入這些狀態，選單關閉（`reason=focus`）。這時視窗沒有失去焦點，但畫面換掉了。選片畫面換掉畫面時也用這個原因：

- 音軌與字幕面板、速度選單開著。這時面板就是畫面上的選單（同一時間最多 1 個選單）。
- 選集面板、下一集倒數、「還在看嗎」的提示開著。
- 錯誤畫面（含 E123）、片尾畫面（REQ-UX-034）、播放器已關閉。

## 2. 項目與現有的入口

每個項目都呼叫現有的函式。不加請求種類。

| 代號 | 文字 | 呼叫 | 相同的現有入口 |
|---|---|---|---|
| `pause` | 播放中：「暫停」。暫停或播完：「播放」 | `Player::toggle_pause("context", …)` | `Space`、`K`、控制列的播放鍵 |
| `tracks` | 音軌與字幕 | `Player::toggle_panel("context")` | `A`、控制列的音軌與字幕按鈕 |
| `fullscreen` | 視窗模式：「全螢幕」。全螢幕：「離開全螢幕」 | `Player::toggle_fullscreen("context")` | `F`、控制列的全螢幕鍵 |
| `back` | 返回 | 選片視窗內：`Player::close("context")`。獨立視窗：關閉視窗，和 `Q` 相同 | 返回按鈕。獨立視窗沒有返回按鈕，對應 `Q` |

- 文字依開選單時的狀態。
- 播完時播放鍵是「重播」。`toggle_pause` 這時從頭播放。選單的文字寫「播放」。

## 3. 版面與位置

- 樣式用 `theme::context_menu`，和選片畫面相同。沒有新的常數。
- 滑鼠開啟：選單左上角在游標的位置。右邊或下面放不下時，往左或往上開（`context_menu::place`）。
- 鍵盤開啟（選單鍵、`Shift`+`F10`）：焦點元件是影片畫面，選單左上角在影片畫面的左上角。
- 視窗的範圍是播放畫面的整個區域（`ui.max_rect()`）。全螢幕時是整個螢幕。選單的 4 個邊都在範圍內。
- 選單畫在最上層（`Order::Foreground`），蓋住控制列、字幕與「跳過片頭」按鈕。

## 4. 和控制列、游標、播放的關係

| 項目 | 選單開著時 |
|---|---|
| 播放 | 照常進行，不暫停 |
| 控制列 | 不隱藏（REQ-PLAY-043）。和面板開著時相同，加在 `bar_stays` |
| 游標 | 不隱藏。游標跟控制列一起隱藏，所以同上 |
| 按鍵 | 全部由選單處理（方向鍵、`Enter`、`Esc`）。播放器收不到，所以 `Space` 不暫停，`Esc` 不離開全螢幕 |
| 滾輪 | 選單拿掉，播放器收不到 |
| 左鍵按在選單外面 | 關閉選單（`reason=outside`）。這次按下與放開不交給播放器：不暫停，不算雙擊的 1 下，不拖動視窗，不按控制列的按鈕 |

右鍵不觸發左鍵的動作：

- 影片畫面的點選、雙擊與拖動視窗（`VideoPointer`）只看左鍵。右鍵不暫停（REQ-PLAY-011），不算雙擊的 1 下（REQ-PLAY-040），不拖動視窗（REQ-PLAY-044）。最大化時的規則（DEF-BACK-SHRINK）也只看左鍵。
- 進度條只看左鍵（`player_bar.rs` 的 `seek_input`：`dragged_by(Primary)`、`drag_stopped_by(Primary)`、`clicked`）。右鍵按住拖動不改顯示的時間，放開時不跳轉。測試：`player_bar::tests::progress_bar_left_button_only`。
- 音量滑桿是 egui 的 `Slider`，任何按鍵都會改值。左鍵沒有按著或放開，而其他按鍵按著或放開時（`other_button`），不套用這次的改變。

## 5. 每 1 格的呼叫順序

照 `UX-CONTEXT-MENU-BROWSE.md` 第 6 節：

1. `raw_input_hook`：`Player::raw_input` 加入腳本的事件，再呼叫 `Host::raw_input`。獨立視窗由 `Standalone`、`Retrying` 呼叫。選片視窗內播放時，由選片視窗的 `raw_input_hook` 呼叫。
2. `run_script` 之後、播放器處理按鍵之前（`next_pass`、`skip_pass`、`keys` 之前）：`Host::keys`。
3. 畫完影片、控制列、選集面板與「跳過片頭」按鈕之後：影片畫面收到右鍵的點選時呼叫 `open`。按下的位置在控制列或返回按鈕內時不開。
4. `take_key_open` 為真時，在影片畫面的左上角呼叫 `open`。
5. `draw`，再 `end_frame`。

## 6. log 與腳本

log 照 REQ-UX-073，不印片名與 id：

```
[ui] context open at=player items=pause,tracks,fullscreen,back
[ui] layout context menu=<x>,<y>,<寬>,<高> anchor=<x>,<y> window=<寬>,<高> via=<mouse 或 key>
[ui] context pick=<代號>
[ui] context close reason=<pick、esc、outside、focus 或 reopen>
```

選項目的結果用現有的 log 確認：`pause via=context`、`play via=context`、`menu panel …`、`fullscreen=true via=context`、`back via=context`、`quit via=context`。

`test-play` 的 `NFVIEW_UI_SCRIPT` 新增 2 個動作（寫法和選片畫面相同）：

| 動作 | 內容 |
|---|---|
| `rtap=<x>,<y>` | 游標移到 `x`,`y`，按下右鍵，放開右鍵，各 1 格（lead 決定 121） |
| `window-focus=off` | 送出「視窗失去焦點」的事件。`on` 送出「視窗取得焦點」。用來測 `reason=focus` |

鍵盤開啟用現有的 `key=menu`。

## 7. 選片畫面的修正（PR #370 review 的 nit）

`browse.rs` 的 `flick_input`：選單開著時不處理拖動與慣性。在選單項目上按住左鍵拖動，不拖動底下的排，也不停住正在慣性捲動的排。測試：`flick_ignored_under_context_menu`。
