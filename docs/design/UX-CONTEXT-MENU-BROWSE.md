# UX-CONTEXT-MENU-BROWSE：卡片與詳細頁的集的右鍵選單

需求：REQ-UX-073、REQ-UX-074、REQ-UX-075（`docs/requirements/ux-flow.md`）。issue #367。腳本動作見 lead 決定 121（`handoff/KICKOFF-lead.md`）。

本功能是 REQ-UX-052 的例外。使用者指定要有右鍵選單（`handoff/USER-CONTEXT-MENU.md`）。網頁版的右鍵是瀏覽器本身的選單，沒有可參考的版面。版面照 2 個現有的選單：

- 頂端列的「瀏覽」選單（`src/browse_home.rs`，`draw_bar`）。
- 播放器的音軌與字幕面板（`theme::player_menu`）。

播放畫面的選單（REQ-UX-076）由 UX-CONTEXT-MENU-PLAYER 做。它用本任務的選單元件（第 6 節）。

## 1. 範圍

| 位置 | `at=` | 項目（代號） | 不開選單的情況 |
|---|---|---|---|
| 首頁、頂端列各頁（節目、電影、我的清單等）的排的卡片，含繼續觀看 | `card` | `play`、`details`，服務支援寫入時加 `mylist` | — |
| 展開的卡片（REQ-UX-004） | `card` | 同上 | — |
| 搜尋結果的卡片 | `card` | 同上 | — |
| 詳細頁的集 | `episode` | `play` | 還沒上線的集（REQ-UX-071，見第 7 節） |
| 其他位置 | — | — | 不開選單，也不做其他事 |

「其他位置」包含：排名稱、頂端列、主打區、排的箭頭、頁面的空白、詳細頁的簡介、季名、「選集」標題、按鈕。

下列畫面開著時，不開選單：

- 設定檔選單、服務的移除與新增畫面、重新登入畫面。
- 瀏覽選單、換集的轉場、「準備播放…」、播放畫面。

## 2. 項目與現有的入口

每個項目都呼叫現有的函式。不加請求種類。

| 代號 | 文字 | 呼叫 | 相同的現有入口 |
|---|---|---|---|
| 卡片 `play` | 播放 | `Model::card_press(…, CardHit::Play)` | 展開卡片的播放鍵 |
| 卡片 `details` | 詳細資料 | 首頁與各頁：`Model::click_home(排, 位置)`。搜尋：`App::open_result` | 點卡片、`Enter` |
| 卡片 `mylist` | 加入我的清單／從我的清單移除 | `Model::card_press(…, CardHit::MyList)` | 展開卡片的我的清單按鈕 |
| 集 `play` | 播放這一集 | `Model::request_play(Some(集))` | 點這一集 |

- `mylist` 只在 `Model::list_button` 有值時顯示。值是 `None` 時，服務不支援寫入，不顯示項目，也不顯示成停用。
- `mylist` 的文字依開選單時的狀態：不在清單中是「加入我的清單」，在清單中是「從我的清單移除」。展開卡片的按鈕只寫「移除」，旁邊有清單的圖示。選單沒有圖示，所以寫出清單的名稱。
- 開選單時記住卡片的排與位置。選 `details` 時，這個位置的片子 id 和開選單時不同（排已經更新），改用 `Model::open_details` 開同一部片。
- 不做「從繼續觀看移除」與「從頭播放」（REQ-UX-074 (d)、REQ-UX-075）。

## 3. 版面與尺寸

常數在 `src/theme.rs` 的 `context_menu`。

| 項目 | 值 | 來源 |
|---|---|---|
| 背景 | rgb(30, 30, 30) | 和瀏覽選單的 `home::MENU_BG` 相同 |
| 外框 | 1 px，rgb(70, 70, 70) | 和音軌與字幕面板的 `player_menu::FRAME_LINE` 相同 |
| 圓角 | 4 | 和瀏覽選單相同 |
| 內距（外框到項目） | 4 | 和瀏覽選單的背景外擴相同 |
| 項目高 | 36 | 和瀏覽選單的項目相同 |
| 項目最小寬 | 180 | 和瀏覽選單的項目相同 |
| 文字左右內距 | 16 | 頂端列項目的左右內距 |
| 文字 | 16 px，白色，靠左，垂直置中 | 頂端列的字級 |
| 滑鼠所在的項目 | 背景 rgba(255, 255, 255, 0.1)，圓角 4 | 頂端列的 `BAR_BG_HOVER` |
| 鍵盤焦點 | 白色 2 px 框，畫在項目內側，圓角 4 | 瀏覽選單的焦點框（REQ-STY-010） |
| 游標 | 項目上是手形，內距上是一般游標 | REQ-UX-065 |

- 選單寬 = max（180，最寬的文字 + 2 × 16）+ 2 × 4。
- 選單高 = 項目數 × 36 + 2 × 4。高度超過視窗時，高度改成視窗高度，項目可以捲動（第 4.4 節）。
- 只用中性色。不用服務的品牌配色。

## 4. 狀態與互動

### 4.1 開啟

- 滑鼠：在位置上按右鍵，放開時開選單。選單左上角在游標的位置。
- 鍵盤：焦點在位置上時，按選單鍵或 `Shift`+`F10`。選單左上角在焦點元件的左上角。
  - 首頁與各頁：焦點的卡片。焦點在頂端列或主打區時，不開。
  - 搜尋：焦點的結果卡片。焦點在文字欄時，不開。
  - 詳細頁：焦點的集（藍框的那一集）。焦點在我的清單按鈕時，不開。電影的詳細頁沒有集，不開。
  - 焦點元件不在畫面中時，不開。
- 用滑鼠開啟時，沒有項目有鍵盤焦點。用鍵盤開啟時，第 1 項有鍵盤焦點。
- 選單開啟時，展開的卡片關閉，也不再展開。

### 4.2 位置

- 選單往右下開：左上角在開啟的位置。
- 右邊放不下時，往左開：選單的右邊在開啟的位置。
- 下面放不下時，往上開：選單的下邊在開啟的位置。
- 往左或往上後仍然超出視窗時，把選單推回視窗內。選單的 4 個邊都在視窗內。
- 單元測試：`context_menu::tests::place_*`。

### 4.3 操作

| 輸入 | 結果 |
|---|---|
| 下鍵、上鍵 | 鍵盤焦點移到下一項或上一項。到第 1 項或最後 1 項時停住，不繞回 |
| `Enter` | 執行焦點的項目，關閉選單（`reason=pick`）。沒有焦點時不做事 |
| 左鍵點項目 | 執行該項目，關閉選單（`reason=pick`） |
| `Esc` | 關閉選單（`reason=esc`） |
| 左鍵按在選單外面 | 關閉選單（`reason=outside`）。這次按下與放開不交給頁面：不開詳細頁，不按按鈕，不開始拖曳 |
| 右鍵按在選單外面，放開的位置是第 1 節的位置 | 關閉舊選單（`reason=reopen`），在新位置開新選單 |
| 右鍵按在選單外面，放開的位置不是第 1 節的位置 | 關閉選單（`reason=outside`） |
| 右鍵按在選單裡面 | 不做事 |
| 視窗失去焦點 | 關閉選單（`reason=focus`） |
| 選單開著時，畫面被換掉（例如第 1 節的其他畫面開啟） | 關閉選單（`reason=focus`） |
| 其他按鍵、文字輸入、`Tab` | 不做事，也不交給頁面 |
| 滾輪 | 游標在選單上：捲動選單（第 4.4 節）。其他位置：不做事，頁面不捲動 |

- 選單開著時，頁面收不到按鍵。所以關閉後，焦點還在開選單前的元件。
- 右鍵不觸發左鍵的動作：不開詳細頁，不算點選，不開始拖曳（REQ-UX-069 只看左鍵）。
- 同一時間最多 1 個選單。

### 4.4 捲動

- 項目放得下時，不捲動。第 1 版的項目最多 3 個，高 116，比視窗的最小高度小，所以實際上不捲動。
- 放不下時（給 UX-CONTEXT-MENU-PLAYER 與之後的項目）：
  - 顯示從 `top` 開始放得下的項目。
  - 鍵盤焦點移到看不到的項目時，捲到這個項目。
  - 游標在選單上時，滾輪 1 格捲 1 項。
  - 沒有動畫。REQ-UX-068 (d) 的動畫在有長的右鍵選單時再加。

## 5. log 與腳本

設 `NFVIEW_UI_LAYOUT=1` 時，log 印：

| 時機 | 行 |
|---|---|
| 開啟 | `[ui] context open at=<card、episode 或 player> items=<代號,…>` |
| 開啟（版面） | `[ui] layout context menu=<x>,<y>,<寬>,<高> anchor=<x>,<y> window=<寬>,<高> via=<mouse 或 key>` |
| 選項目 | `[ui] context pick=<代號>` |
| 關閉 | `[ui] context close reason=<pick、esc、outside、focus 或 reopen>` |

- log 不印片名與 id。
- 選項目的結果用現有的 log 確認，例如 `card play id=…`、`play request id=…`、`list send …`、`focus page=…`。

`NFVIEW_UI_SCRIPT` 的動作（`browse`）：

| 動作 | 內容 |
|---|---|
| `rtap=<x>,<y>` | 游標移到 `x`,`y`，按下右鍵，放開右鍵，各 1 格。和 `tap=` 同一種寫法（lead 決定 121） |
| `key=menu` | 選單鍵（egui 的 `Key::Menu`）。現有的 `key=` 寫法 |
| `key=shift+f10` | `Shift`+`F10`。`key=` 新增修飾鍵的寫法：`shift+`、`ctrl+`、`alt+` 加在鍵名前面，可以多個 |
| `window-focus=off` | 送出「視窗失去焦點」的事件。`on` 送出「視窗取得焦點」。用來測 `reason=focus` |

點選單外面用現有的 `tap=`。

## 6. 選單元件（給 UX-CONTEXT-MENU-PLAYER）

檔案：`src/context_menu.rs`。和畫面無關，只用 egui 與 `theme::context_menu`。

```rust
pub struct Item { pub code: &'static str, pub label: String }
pub enum Reason { Pick, Esc, Outside, Focus, Reopen }
pub struct Host<T> { pub log: bool, … }   // T：畫面自己的目標，例如哪張卡片

impl<T> Host<T> {
    pub fn is_open(&self) -> bool;
    pub fn raw_input(&mut self, events: &mut Vec<egui::Event>);           // raw_input_hook 中呼叫
    pub fn keys(&mut self, ctx: &egui::Context, can_open: bool) -> Option<(T, &'static str)>;
    pub fn take_key_open(&mut self) -> bool;                               // 選單鍵或 Shift+F10
    pub fn open(&mut self, ctx: &egui::Context, at: &'static str, items: Vec<Item>, anchor: egui::Pos2, screen: egui::Rect, via_key: bool, target: T);
    pub fn draw(&mut self, ctx: &egui::Context) -> Option<(T, &'static str)>;
    pub fn end_frame(&mut self, ctx: &egui::Context);
    pub fn close(&mut self, reason: Reason);
}
pub fn place(anchor: egui::Pos2, size: egui::Vec2, screen: egui::Rect) -> egui::Rect;
```

每 1 格的呼叫順序：

1. `raw_input_hook`：`raw_input`。處理選單外面的按下、視窗失去焦點、滾輪。左鍵按在外面時，拿掉這次按下與之後的放開，關閉選單。
2. 腳本的按鍵加入之後、頁面處理按鍵之前：`keys`。選單開著時，拿掉這一格所有的按鍵與文字，處理方向鍵、`Enter`、`Esc`。選單關著、`can_open` 為真時，拿掉選單鍵與 `Shift`+`F10`，記住要用鍵盤開啟。回傳選到的項目。
3. 畫頁面。位置收到右鍵的點選（`Response::secondary_clicked`）時，呼叫 `open`。舊選單以 `reason=reopen` 關閉。
4. 頁面畫完：`take_key_open` 為真，而且有焦點元件時，用焦點元件的左上角呼叫 `open`。
5. `draw`：畫選單，回傳左鍵點到的項目。
6. `end_frame`：右鍵按在外面、放開時沒有開新選單，以 `reason=outside` 關閉。

`keys` 與 `draw` 回傳項目時，元件已經印 `pick=` 與 `close reason=pick`。畫面只要執行項目。

## 7. 還沒上線的集

REQ-UX-075 (3)：還沒上線的集不開選單。DEF-EP-UNRELEASED 還沒合併，集的資料沒有上線狀態，所以本任務的每 1 集都開選單。DEF-EP-UNRELEASED 加上線狀態時，在 `browse_details.rs` 的集的右鍵處理加上「還沒上線就不回報右鍵」。本條的驗收在那時做。

## 8. 驗收的做法

用 `tools/headless.sh`，暫時的 `HOME` 與 3 個 XDG 變數，`NFVIEW_UI_LAYOUT=1`。座標從 `[ui] layout` 的行取得：

- 卡片：`[ui] layout home` 的排頂端與卡片尺寸。
- 集：`[ui] layout details`（或詳細頁的截圖）。
- 選單的邊：`[ui] layout context menu=`。和 `window=` 比較，確認 4 個邊都在視窗內。

截圖用 `shot=`，窄版（`size=900,700`）與寬版（1280×720）各 1 張。
