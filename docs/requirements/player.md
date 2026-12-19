# 播放器需求（第一階段）

本文件把 `docs/gui/spec.md` 第一階段的範圍寫成可驗收的條目。里程碑定義見 `docs/gui/plan.md`。

## 用詞

| 詞 | 意思 |
|---|---|
| 測試內容 | `src/testcontent.rs` 的 Shaka 公開測試內容，有 2 部。Sintel：1080p H.264，1 條音軌（en），字幕 nl en fr de it pl pt ru es vi。Angel One：音軌 en es fr it de，字幕 en el fr pt-BR，G6 加入。另有自寫的中文測試字幕 `tests/fixtures/subs/zh-Hant.vtt`，G4 加入 |
| 控制列 | 播放畫面下方的介面列，有播放鍵、進度條、音量、字幕選單、音軌選單、全螢幕鍵 |
| 播放器 | `nfview` 執行檔 |
| 播放啟動指令 | `nfview play <網址或 id>`。從命令列輸入網址或 id 啟動播放 |
| 測試播放指令 | `nfview test-play [秒數]`。用測試內容播放影片與英文音軌。G3 加入，G5 加上控制列 |
| 恢復播放 | 畫面開始更新，而且音訊時鐘開始前進 |

## 條目格式

每個條目有 4 欄：REQ-ID、敘述、驗收條件、里程碑。

- 驗收條件寫明驗證用的指令或操作，以及通過的數值。
- 含 Netflix 的驗收只由 qa 執行。同一時間只播 1 部，播完確認 license 已釋放。其他驗收只用測試內容。
- 開視窗或出聲音的驗收一律用主 tree 的 `tools/headless.sh <指令>` 執行，例如 `tools/headless.sh ./target/release/nfview test-play 20`。不可在使用者桌面開測試視窗。
- `tools/headless.sh` 把聲音送到不出聲的 null sink `nfnull`。測試聲音不可從使用者喇叭播出。不可使用 worktree 內的舊版 `tools/headless.sh`，不可自己設定 `WAYLAND_DISPLAY`。
- 需要截圖時，用程式內部輸出的畫面，不截桌面。
- 聲音的驗收讀程式內統計，不靠耳朵。設 `NFVIEW_AUDIO_STATS=1` 執行，播放器每秒在 log 印 1 行 `[audio] stats`，欄位有 `frames`、`rms_src`、`rms_out`、`gain`、`track`。第一次出現聲音時印 `[audio] first sound unix=<unix 時間>`。靜音狀態看 `[ui]` 行的 `muted=true` 或 `muted=false`。量法來源是 lead 決定 27 與 30。
- 音量、靜音、暫停、播放、跳轉、切換音軌之後的第一行 `[audio] stats` 是混合值，略過不判。驗收條件中的「每一行」從事件後第二行算起。
- 跳轉恢復時間看 log 中 `[seek]` 行的 `resume_ms`。每次跳轉都記錄 `resume_ms`，qa 報告列出全部數值與最大值。判定值是 `resume_ms - (v_ttfb - v_req)`，只扣測試內容主機的回應時間。`v_req` 與 `v_ttfb` 是影片第 1 個片段送出請求與收到第一個位元組的時間，都從呼叫跳轉起算（`docs/perf/seek.md` 的 `NFVIEW_SEEK_TRACE` 表）。設 `NFVIEW_SEEK_TRACE=1` 時，2 個值印在同一次跳轉的 `[seek-trace]` 行。`v_ttfb` 或 `v_req` 是 `-` 時，判定值就是 `resume_ms`。目標在 fragment 開頭時，判定值 ≤ 1000。其他目標的判定值 ≤ 3000。Sintel 的 fragment 開頭是 4 秒的整數倍。暫停中跳轉改看 `frame_ms`，意思是從跳轉到交出第一張目標畫面的時間，判定值是 `frame_ms - (v_ttfb - v_req)`，上限和 `resume_ms` 相同。qa 報告照舊列出原始的 `resume_ms`、`frame_ms`、`v_req` 與 `v_ttfb`。主機的回應時間不屬於播放器，所以扣掉。來源是 issue #107 lead 的建議、pm 決定與 lead 的修正（只扣 `v_ttfb - v_req`）。恢復時間受網路速度與內容的關鍵畫格間隔限制，量法來源是 lead 決定 35 與 pm 決定（`handoff/KICKOFF-pm.md`）。G7 用 Netflix 實測時，qa 另外記錄 `resume_ms`。
- 網路中斷一律用 `NFVIEW_INJECT_NET_ERR=<開始秒數>:<持續秒數>[:<範圍>]` 模擬。秒數從程序啟動起算。這段時間內，該範圍的請求不送出，直接失敗。範圍是 `all`（預設）、`media`、`msl`、`catalog`，可用逗號列多個。0.4.0 起，`catalog` 是所有服務的目錄，`catalog.<服務 id>` 是單一服務的目錄（`docs/multiservice/plan.md` 第 9 節）。不可切斷本機網路，例如不可執行 `nmcli networking off`。量法來源是 lead 決定 30 與 31。
- 不可錄 `nfnull` 的 monitor。錄音等於把解密後的音訊送給其他程序。
- 音質與嘴型等主觀項目，每個正式版由使用者用 `nfview-rc` 人工確認 1 次。

## 1. 啟動

| REQ-ID | 敘述 | 驗收條件 | 里程碑 |
|---|---|---|---|
| REQ-PLAY-001 | 播放器從命令列接受網址或 id，開啟視窗並開始播放。 | qa 執行 `nfview play <網址>` 與 `nfview play <id>` 各 1 次。兩次都在 10 秒內出現畫面與聲音。 | G7 |
| REQ-PLAY-002 | 播放器用測試內容開啟完整播放畫面，包含控制列。 | 啟動前記下 `date +%s.%3N`，再執行 `nfview test-play`。5 秒內出現畫面與控制列。log 的 `first sound unix=` 減去啟動時間 ≤ 5.0。 | G5 |

## 2. 播放與暫停

| REQ-ID | 敘述 | 驗收條件 | 里程碑 |
|---|---|---|---|
| REQ-PLAY-010 | 使用者可用控制列的播放鍵切換播放與暫停。 | 執行 `nfview test-play`，按播放鍵 10 次。每次在 200 ms 內切換狀態。暫停時畫面停住。暫停後每一行 `[audio] stats` 的 `frames=0`，或 `rms_out` ≤ -90 dBFS。 | G5 |
| REQ-PLAY-011 | 使用者點一下影片畫面，可切換播放與暫停。拖動視窗（REQ-PLAY-044）不算點一下。 | 在影片畫面點 10 次。每次切換狀態，結果和 REQ-PLAY-010 相同。 | G5 |
| REQ-PLAY-012 | 暫停後恢復播放時，影片與音訊從暫停位置繼續。 | 暫停 10 秒後恢復。控制列時間和暫停前相差小於 0.5 秒。 | G5 |
| REQ-PLAY-013 | 影音同步誤差小於 50 ms。誤差是 `畫面 pts − 音訊時鐘`，時鐘已扣輸出延遲。從第 5 秒起，每 5 秒取 1 個量測點。這個量法不含喇叭與螢幕的實體延遲。 | 執行 `nfview test-play 60`。log 中 10 個以上量測點的 `畫面 pts − 音訊時鐘` 絕對值都小於 50 ms。 | G3 |
| REQ-PLAY-014 | 影片與音訊都播到最後一個樣本。播到片尾時，播放器停在最後一張畫面，控制列顯示結束狀態。 | 跳到片尾前 10 秒，等播完。畫面停住，沒有錯誤訊息，程序沒有結束。log 的播出長度和片長相差小於 1 秒。 | G6 |

## 3. 跳轉

| REQ-ID | 敘述 | 驗收條件 | 里程碑 |
|---|---|---|---|
| REQ-PLAY-020 | 使用者拖動或點擊進度條，可跳到任意位置。 | 在進度條上取 10 個不同位置，其中至少 3 個在 fragment 開頭。每次的 `resume_ms` 符合條目格式的跳轉上限。控制列時間和目標相差小於 2 秒。 | G6 |
| REQ-PLAY-021 | 使用者可用按鍵往前或往後跳 10 秒。 | 按右方向鍵與左方向鍵各 10 次。每次的 `resume_ms` 符合條目格式的跳轉上限。控制列時間增加或減少 10 秒，誤差小於 2 秒。 | G6 |
| REQ-PLAY-022 | 跳轉目標超出範圍時，播放器把目標限制在片頭或片尾。 | 在 0:05 按左方向鍵，時間變成 0:00。在片尾前 5 秒按右方向鍵，結果和 REQ-PLAY-014 相同。 | G6 |
| REQ-PLAY-023 | 暫停中跳轉時，播放器顯示目標位置的畫面，並保持暫停。 | 暫停後拖動進度條。畫面更新成目標位置，`[seek]` 行或 `[ui] ... seek done` 行的 `frame_ms` 符合條目格式的跳轉上限。暫停中的 `resume_ms` 包含暫停時間，不用來判定。跳轉後到恢復播放前，每一行 `[audio] stats` 的 `frames=0`，或 `rms_out` ≤ -90 dBFS。 | G6 |
| REQ-PLAY-024 | 跳轉後，影音同步與字幕時間正確。 | 跳轉 10 次。每次跳轉後，同步誤差小於 50 ms，字幕在 1 秒內顯示目標時間的內容。 | G6 |

## 4. 音量與靜音

| REQ-ID | 敘述 | 驗收條件 | 里程碑 |
|---|---|---|---|
| REQ-PLAY-030 | 使用者可用控制列的音量滑桿調整音量，範圍 0–100%。 | 把滑桿拉到 0%、50%、100%。0% 時 `gain=0.00`，`rms_out=-inf`。100% 時 `gain=1.00`。50% 時 `gain=0.50`，而且每一行 `rms_out − rms_src` 和 `20·log10(gain)` 相差 ≤ 0.5 dB。 | G5 |
| REQ-PLAY-031 | 使用者可用按鍵調整音量，每次 10%。 | 按上方向鍵與下方向鍵各 5 次。控制列音量每次改變 10%。音量到 0% 或 100% 後不再改變。 | G5 |
| REQ-PLAY-032 | 使用者可切換靜音。取消靜音時，音量回到靜音前的值。 | 把音量設為 70%，按 `M` 兩次。`[ui]` 行出現 `muted=true` 後，`gain=0.00`，`rms_out=-inf`。`[ui]` 行出現 `muted=false` 後，`gain=0.70`，`rms_out − rms_src` 條件和 REQ-PLAY-030 相同。 | G5 |
| REQ-PLAY-033 | 調整音量與靜音不改變影音同步。 | 切換靜音 10 次，再量同步誤差。誤差小於 50 ms。 | G5 |
| REQ-PLAY-034 | 播放器記住上次的音量與靜音狀態，下次播放沿用（使用者要求，`handoff/USER-VOLUME-REMEMBER.md`）。所有服務與本機播放共用 1 組值，因為輸出的是同 1 個裝置。音量用 0～100 的整數存，靜音另存 1 個開關。靜音時，靜音前的音量照樣保存，取消靜音時回到這個音量（REQ-PLAY-032）。存在 `~/.config/omniplay/settings.json`，`test-*` 指令與 `--fake` 改用 `$XDG_CONFIG_HOME/omniplay/fake/settings.json`（REQ-CLI-063）。寫法和 REQ-PLAY-059 相同：暫存檔、權限 0600、`rename`。存的時機：音量或靜音改變後，0.5 秒內沒有再改變時存 1 次。離開播放時，有沒存的改變就再存 1 次。拖動滑桿時不每格都寫檔。每次寫檔，log 印 1 行 `volume saved=<0～100> muted=<true 或 false>`。播放開始時讀回。沒有存過、檔案損壞、值超出 0～100 時，用預設值（音量 100%，不靜音），log 印 1 行警告，不中斷播放。log 印 1 行 `volume restored=<0～100> muted=<true 或 false>`。 | `test-play` 讀寫 `$XDG_CONFIG_HOME/omniplay/fake/settings.json`（REQ-CLI-063），本條驗收的 `settings.json` 都指這個檔。每項開始前刪除暫時 `HOME` 的這個檔。用 `tools/headless.sh ./target/release/omniplay test-play 20` 播放。(1) 不設定：log 有 `volume restored=100 muted=false`。(2) 按下鍵 3 次，音量 70%，停 1 秒後結束。`settings.json` 的權限是 0600，音量是 70。重新播放，log 有 `volume restored=70 muted=false`，控制列音量是 70%，`gain=0.70`。(3) 按 `M` 靜音後結束。重新播放：log 有 `muted=true`，`gain=0.00`。按 `M`，音量回到 70%。(4) 用 `NFVIEW_UI_SCRIPT` 在 1 秒內把滑桿從 100% 拖到 30%：log 的 `volume saved` 最多 2 行，最後 1 行是 30。(5) 把 `settings.json` 的音量改成 150，與改成文字：各重新播放 1 次，log 有警告與 `volume restored=100`，播放正常。(6) 改了音量之後，`settings.json` 中的其他設定（例如台灣用語）不變。 | PLAY-VOLUME-REMEMBER |

## 5. 全螢幕

| REQ-ID | 敘述 | 驗收條件 | 里程碑 |
|---|---|---|---|
| REQ-PLAY-040 | 使用者可用控制列的全螢幕鍵、按 `F` 或雙擊畫面，切換全螢幕。拖動視窗（REQ-PLAY-044）不算雙擊的其中 1 下。 | 每種方式各切換 5 次。每次在 1 秒內完成切換，播放不中斷。 | G5 |
| REQ-PLAY-041 | 使用者在全螢幕按 `Esc`，播放器回到視窗模式。 | 在全螢幕按 `Esc` 5 次。每次回到原視窗大小。原生 Wayland 只驗大小，比對 log 中 `inner` 尺寸和進入全螢幕前相同。Wayland 不讓程式知道視窗位置，所以位置只在 X11 驗收（目前有已知缺陷 DEF-X11-FS-POS）。 | G5 |
| REQ-PLAY-042 | 畫面依視窗大小等比例縮放，空白處填黑色。 | 把視窗改成 4:3、16:9、21:9 各 1 次。畫面比例不變形，空白處是黑色。 | G3 |
| REQ-PLAY-043 | 全螢幕播放時，滑鼠停止 3 秒後，控制列與游標隱藏。移動滑鼠後再出現。 | 全螢幕播放，停住滑鼠 3 秒，控制列與游標隱藏。移動滑鼠，200 ms 內出現。 | G5 |
| REQ-PLAY-044 | 視窗模式時，使用者在影片畫面按住滑鼠左鍵拖動，可以移動整個視窗（使用者指定，2026-12-16，REQ-UX-052 的例外，不照網頁版）。按下後，游標移動距離（從按下的位置算起）超過 6 個邏輯像素，而且左鍵還按著，才開始拖動。開始後由視窗系統移動視窗（做法由 lead 依 Wayland 與 X11 決定），放開左鍵結束。拖動不觸發點一下（REQ-PLAY-011）與雙擊（REQ-PLAY-040），播放狀態不變。沒有超過門檻就放開，算點一下，行為照 REQ-PLAY-011 與 REQ-PLAY-040。按下的位置在控制列、選單、面板、按鈕（例如返回按鈕）上時，不拖動，照原本的操作。全螢幕時不拖動。視窗最大化時不拖動，按下並移動不做事。沒有超過門檻就放開，照 REQ-PLAY-011 與 REQ-PLAY-040。理由：視窗系統拖動最大化的視窗時，先取消最大化，視窗縮小（lead 決定，`docs/triage/DEF-BACK-SHRINK.md`）。 | (1) `cargo test` 用滑鼠事件序列檢查判定，全部通過：(a) 按下、移動 5 px、放開：算點一下，切換 1 次播放狀態，沒有拖動。(b) 按下、移動 7 px：開始拖動 1 次。放開後播放狀態不變，沒有點一下。(c) 2 次 (a) 在雙擊時間內：切換全螢幕。(d) (b) 之後在雙擊時間內做 1 次 (a)：不切換全螢幕。(e) 全螢幕時做 (b)：沒有拖動。(f) 在控制列、選單、返回按鈕上做 (b)：沒有拖動，原本的操作照常。(g) 視窗最大化時做 (b)：沒有拖動，沒有點一下，播放狀態不變。放開後在雙擊時間內做 1 次 (a)：不切換全螢幕。(2) 執行 `tools/headless.sh ./target/release/omniplay test-play 30`，用 `NFVIEW_UI_SCRIPT` 送 1 次拖動（100 px）與 1 次點一下（腳本加拖動的動作）。log 有 1 次視窗移動的請求，拖動前後的播放狀態相同，點一下切換 1 次。全螢幕重做，log 沒有視窗移動的請求。視窗最大化重做，結果相同。(3) 視窗實際移動：X11 用 lead 指定的方式送拖動 100 px，視窗位置改變 ≥ 80 px，方向相同。Wayland 不讓程式知道視窗位置，由使用者用 `omniplay-rc` 確認 1 次。 | UX-WINDRAG、DEF-BACK-SHRINK（最大化時不拖動） |

## 6. 字幕

| REQ-ID | 敘述 | 驗收條件 | 里程碑 |
|---|---|---|---|
| REQ-PLAY-050 | 使用者可從字幕選單選擇語言。選單列出內容提供的所有字幕語言。 | 執行 `nfview test-subs` 取得語言清單。字幕選單的項目和清單相同。選每個語言 1 次，字幕在 1 秒內換成該語言。 | G5 |
| REQ-PLAY-051 | 使用者可從字幕選單關閉字幕。 | 選「關閉」。1 秒內字幕消失。強制字幕片段仍然顯示。 | G5 |
| REQ-PLAY-052 | 字幕預設語言由命令列參數 `--sub-lang` 或環境變數 `NFVIEW_SUB_LANG` 決定，預設值是 `zh-Hant`。設定的語言不存在時，關閉一般字幕。 | 不帶參數執行 `nfview test-play`。Sintel 沒有 `zh-Hant`，所以一般字幕關閉。執行 `nfview test-play --sub-lang en` 與 `NFVIEW_SUB_LANG=en nfview test-play`，字幕都是英文。執行 `nfview test-play --subs tests/fixtures/subs/zh-Hant.vtt`，字幕是正體中文。 | G5 |
| REQ-PLAY-053 | 字幕時間正確。 | Sintel 英文字幕與 `tests/fixtures/subs/zh-Hant.vtt` 各取 10 句，對照 WebVTT 時間。每句出現與消失時間相差小於 100 ms。Netflix 部分由 qa 對照網頁版。 | G4 |
| REQ-PLAY-054 | 中文字幕正常顯示，`<i>`、`<b>` 標記與 `line:`、`position:` 定位生效。 | 用 `tests/fixtures/subs/zh-Hant.vtt` 播放含這些標記的字幕片段。中文字形完整，沒有方框。斜體、粗體、位置都正確。 | G4 |
| REQ-PLAY-055 | 系統沒有 Noto Sans CJK 時，播放器顯示警告並改用預設字型。 | 在沒有 Noto Sans CJK 的環境執行 `nfview test-play`。stderr 出現字型警告，播放繼續。 | G4 |
| REQ-PLAY-056 | 字幕底框預設全透明（不透明度 0%）。使用者可用命令列參數 `--sub-bg-opacity <0-100>` 或環境變數 `NFVIEW_SUB_BG_OPACITY` 設定底框的不透明度，單位是百分比。0.4.0 起環境變數改名為 `OMNIPLAY_SUB_BG_OPACITY`，舊名稱的相容見 REQ-CLI-059。兩者都設定時，命令列參數優先。數值不合法時，播放器在 stderr 印警告，改用 0，播放繼續。所有畫字幕的路徑都套用這個設定。 | 用 `tools/headless.sh ./target/release/nfview test-play --subs tests/fixtures/subs/zh-Hant.vtt` 停在有字幕的畫面，取程式內截圖。同一畫面關閉字幕再取 1 張，當作底圖。量測區是底框範圍內、文字以外的像素。(1) 不帶參數：量測區的平均亮度和底圖相差 ≤ 2（0～255 階）。(2) `--sub-bg-opacity 60`：量測區的平均亮度是底圖的 40%，誤差 ±3 階。設 `NFVIEW_SUB_BG_OPACITY=60` 的結果相同。(3) 同時設 `NFVIEW_SUB_BG_OPACITY=60` 與 `--sub-bg-opacity 0`，結果同 (1)。(4) `--sub-bg-opacity 150` 與 `--sub-bg-opacity abc`：stderr 有警告，結果同 (1)。(5) `nfview play --fake` 與 browse 播放重做 (1) 與 (2)。(6) REQ-PLAY-054 回歸通過。 | G5 |
| REQ-PLAY-057 | 字幕軌的語言是正體中文時，播放器把大陸用語轉成台灣用語（使用者需求，lead 決定 101）。只轉用詞，不改字形以外的內容。轉換的語言：`zh-Hant`、`zh-TW`、`zh-HK`、`zh-Hant-TW`、`zh-Hant-HK`，大小寫不分。`zh-HK` 也轉成台灣用語。其他語言、`zh-Hans`、`zh-CN`、只寫 `zh`、圖片字幕都不轉。服務的字幕軌依 manifest 的語言。本機字幕（`--subs`）依檔名的語言（REQ-PLAY-052）。語言不確定時，不轉。字幕解析成 cue 之後、顯示之前，整份字幕轉 1 次，不在每格畫面轉。只轉每段文字，標籤（`<i>`、`<b>`）、時間、位置與樣式不變。強制字幕也照語言條件轉。字典用 OpenCC 1.4.2 的正體轉台灣用語（含詞組，`t2twp`），隨程式提供，不下載，不送任何新請求。轉換後再套用 REQ-PLAY-058 的補充表與例外表。log 印 1 行 `subs twterms on lang=<語言> changed=<改動的字數>`。預設不印字幕內容。使用者開啟 REQ-PLAY-064 的選項時，只另印換掉的詞對（lead 決定 118）。 | `cargo test` 用 `tests/fixtures/subs/twterms/` 的語料檢查（語料見 REQ-PLAY-058）。(1) 語言是 `zh-Hant`、`zh-TW`、`zh-HK`、`ZH-hant` 的字幕軌：每句的結果和預期檔完全相同。(2) 語言是 `zh-Hans`、`zh-CN`、`zh`、`en` 的字幕軌，與圖片字幕：結果和輸入完全相同，log 沒有 `subs twterms on`。(3) `<i>軟件</i>` 轉成 `<i>軟體</i>`，標籤、cue 的時間與位置和轉換前相同。(4) `--subs` 的檔名是 `zh-TW.vtt` 時轉換，是 `subs.vtt`（語言不確定）時不轉。(5) 1000 個 cue 的字幕，轉換時間 ≤ 200 ms（release build）。用 `rg` 搜尋 log：有 `changed=` 的數字，沒有語料的句子。review 檢查程式碼：轉換時沒有網路請求，字典隨程式提供。 | TD-SUB-TWTERMS |
| REQ-PLAY-058 | 補充表與例外表放在同 1 個資料檔 `src/subs_twterms.tsv`，用 `include_str!` 放進執行檔，程式不寫死詞彙（lead 決定 101）。格式：每行 1 筆，欄位用 Tab 分隔。補充是 `add`、原詞、台灣用詞 3 欄；例外是 `keep`、原詞 2 欄；`#` 開頭是註解。OpenCC 的字典不放在這個檔。比對用最長比對優先。例外表只在例外詞本身就是最長比對時生效，較長的詞組照常轉換，例如「打開文件夾」轉成「開啟資料夾」，單獨的「文件」不轉。補充表列 OpenCC 沒有轉、但台灣用語明確的詞。例外表列有歧義的詞，這些詞保持原樣，OpenCC 轉了也還原。原則是不確定就不換。第 1 版的內容：補充表有 `點贊→按讚`。例外表有「項目」「文件」「登錄」「質量」。「質量」放在例外表：大陸用法是「品質」，台灣用法是物理的「質量」，字幕看不出是哪一種，照「不確定就不換」的原則（lead 決定 101 第 4 點交 sa 決定）。驗收語料放在 `tests/fixtures/subs/twterms/`，每句 1 行，另有每句的預期結果。語料至少有 5 類：(a) 使用者的 5 句（opencc-js 1.4.2 的驗證結果）與預期：「這個視頻的默認設置」→「這個影片的預設設定」；「請點贊並訂閱，軟件信息在數據庫裡」→「請按讚並訂閱，軟體資訊在資料庫裡」；「網絡服務器的內存不夠」→「網路伺服器的記憶體不夠」；「打開文件夾」→「開啟資料夾」；「這個項目的質量很好」→ 不變（「項目」「質量」在例外表）。(b) 例外表的 4 個詞，各 1 句，例如「這個項目的文件要先登錄」與「物體的質量不變」，預期結果和輸入相同。(c) OpenCC 漏轉的詞：「點贊」1 句，預期是「按讚」。(d) 明確的大陸用語，各 1 句，預期依 OpenCC 1.4.2：「視頻」→「影片」、「軟件」→「軟體」、「網絡」→「網路」、「信息」→「資訊」、「鼠標」→「滑鼠」。(e) 不該轉的句子：簡體中文 3 句、英文 3 句、已經是台灣用語的正體中文 3 句。 | `cargo test` 用語料檢查：(a)～(d) 的每句結果和預期相同；(e) 的每句結果和輸入相同。在資料檔的例外表加 1 個測試詞，不改程式重跑，這個詞保持原樣。刪掉補充表的「點贊」重跑，「點贊」不轉。review 檢查：程式中沒有寫死補充表與例外表的詞。 | TD-SUB-TWTERMS |
| REQ-PLAY-059 | 台灣用語轉換有 4 個設定來源，優先順序是：命令列參數 > 環境變數 > 畫面上記住的選擇 > 預設（開啟）（lead 決定 102）。命令列參數是 `--sub-twterms <on 或 off>`，環境變數是 `OMNIPLAY_SUB_TWTERMS`（`1` 開啟，`0` 關閉）。值不合法時，stderr 印警告，改用下一個來源。音軌與字幕面板的字幕欄下方有 1 個切換項目「台灣用語」，顯示目前的狀態（開、關）。目前的字幕軌符合 REQ-PLAY-057 的語言條件時，項目可以切換；其他語言時，項目顯示停用。切換後 1 秒內，畫面上的字幕換成轉換後或原始的內容。播放不中斷，不重新下載字幕。畫面上的切換立刻生效，並存進 `~/.config/omniplay/settings.json`，下次播放沿用。`test-*` 指令與 `--fake` 改用 `$XDG_CONFIG_HOME/omniplay/fake/settings.json`（REQ-CLI-063）。寫檔用暫存檔、權限 0600、`rename`，和服務設定檔相同。下次啟動時，命令列參數或環境變數仍然優先於記住的選擇。鍵盤操作：在面板用方向鍵移到「台灣用語」，按 `Enter` 切換，按鍵寫進 `docs/usage.md`。項目只用文字與中性色。關閉時，log 印 `subs twterms off`，字幕和原始內容相同。 | 用 `tools/headless.sh ./target/release/omniplay test-play --subs tests/fixtures/subs/twterms/zh-TW.vtt --sub-lang zh-TW` 停在有「軟件」的 cue，取程式內截圖。預設語言是 `zh-Hant`，和檔名的 `zh-TW` 不同，所以要加 `--sub-lang zh-TW`，字幕才會開啟（PR #255 review N6）。`test-play` 讀寫 `$XDG_CONFIG_HOME/omniplay/fake/settings.json`（REQ-CLI-063），本條驗收的 `settings.json` 都指這個檔。每項開始前刪除暫時 `HOME` 的這個檔。(1) 不設參數：字幕是「軟體」。(2) 加 `--sub-twterms off`：字幕是「軟件」，log 有 `subs twterms off`。(3) 設 `OMNIPLAY_SUB_TWTERMS=0`：結果同 (2)。(4) 同時設 `OMNIPLAY_SUB_TWTERMS=0` 與 `--sub-twterms on`：字幕是「軟體」。(5) `--sub-twterms abc`：stderr 有警告，字幕是「軟體」。(6) 用 `NFVIEW_UI_SCRIPT` 開面板，只用按鍵切換「台灣用語」：1 秒內字幕變成「軟件」，播放時間持續增加，log 沒有新的字幕下載。再切換 1 次，1 秒內變回「軟體」。(7) 切換成關閉後結束，`settings.json` 權限是 0600。不設參數重新執行，字幕是「軟件」，項目顯示「關」。再設 `OMNIPLAY_SUB_TWTERMS=1` 執行，字幕是「軟體」。(8) 用 `--subs` 載入 `en.vtt` 並加 `--sub-lang en`，面板的「台灣用語」顯示停用，按 `Enter` 沒有變化。(9) `omniplay --help` 與 `docs/usage.md` 列出參數、環境變數與面板的操作。review 檢查截圖：項目只用文字與中性色。 | TD-SUB-TWTERMS |
| REQ-PLAY-064 | 台灣用語轉換有 1 個預設關閉的選項，開啟後在 log 列出換掉的詞對（使用者要求，lead 決定 118，`handoff/USER-SUB-TWTERMS-PAIRS.md`）。開啟的方式有 2 種：命令列參數 `--sub-twterms-log`（不帶值，所有指令都有），或環境變數 `OMNIPLAY_SUB_TWTERMS_LOG=1`。名稱照 REQ-PLAY-059 與 REQ-CLI-059。2 種都沒有設定時是關閉。環境變數是 `0` 時關閉，其他的值在 stderr 印警告，當成關閉。這個選項不存進 `settings.json`，畫面上沒有切換項目。開啟時，每次轉換完 1 份字幕，在 `subs twterms on` 那行之後，每個詞對印 1 行 `subs twterms pair <原詞> -> <新詞> x<次數>`。詞對的單位是字典比對：1 次比對到字典的 1 個條目，就是 1 個詞對（lead 決定）。字典中是 1 筆的詞組算 1 個詞對，例如「服務器 -> 伺服器」，不拆成單字。連在一起的 2 個條目算 2 個詞對，例如「打開文件夾」是「打開 -> 開啟」與「文件夾 -> 資料夾」。轉換分 2 段時，第 2 段的詞對，原詞是第 1 段轉換後的文字。例外表保留的詞沒有換，不列出。排序：次數多的在前。次數相同時，照原詞的 Unicode 順序。最多印 100 行。超過時，第 101 行印 `subs twterms pair ... <剩下的詞對數> more`。沒有換掉任何詞（`changed=0`）時，不印詞對。轉換關閉（`subs twterms off`）或語言不轉換時，不印詞對。在面板切換「台灣用語」而重新轉換時，照本條再印 1 次。log 只印詞對與次數。不印整句字幕、時間碼、片名或 id。只寫到 stderr，不寫檔。關閉時（預設）照 REQ-PLAY-057，只印改動的字數。 | `cargo test` 用 cue 的清單檢查產生詞對的函式：(1) 3 個 cue 有「軟件」2 次、「視頻」1 次：結果依序是 `軟件 -> 軟體 x2`、`視頻 -> 影片 x1`。(2) 「服務器」1 次：只有 1 個詞對 `服務器 -> 伺服器 x1`。「打開文件夾」1 次：有 2 個詞對 `打開 -> 開啟 x1`、`文件夾 -> 資料夾 x1`。(3) 只有例外表的詞（「這個項目的質量很好」）：沒有詞對。(4) 有 101 種詞對：輸出 100 行詞對，再加 1 行 `... 1 more`。(5) 2 個詞對的次數相同：照原詞的 Unicode 順序。實測用 `tools/headless.sh ./target/release/omniplay test-play --subs tests/fixtures/subs/twterms/zh-TW.vtt --sub-lang zh-TW`，暫時 `HOME`，開視窗 3 秒後結束。(6) 不設選項：log 有 `subs twterms on`，沒有 `subs twterms pair`。(7) 加 `--sub-twterms-log`：`subs twterms on` 之後有至少 1 行 `subs twterms pair`，每行都符合 `subs twterms pair <原詞> -> <新詞> x<次數>` 的格式。log 沒有語料的整句，沒有 `-->`（時間碼）。(8) 不加參數，改設 `OMNIPLAY_SUB_TWTERMS_LOG=1`：結果同 (7)。設 `OMNIPLAY_SUB_TWTERMS_LOG=abc`：stderr 有警告，結果同 (6)。(9) 加 `--sub-twterms-log --sub-twterms off`：log 有 `subs twterms off`，沒有 `subs twterms pair`。(10) 改用 `en.vtt` 與 `--sub-lang en`，加 `--sub-twterms-log`：沒有 `subs twterms pair`。(11) (7) 結束後，`$XDG_CONFIG_HOME/omniplay/fake/settings.json` 沒有這個選項的欄位，暫時 `HOME` 沒有新的 log 檔。(12) `omniplay --help` 與 `docs/usage.md` 列出參數與環境變數。review 檢查：沒有新的相依套件，沒有新的請求，字幕面板沒有改。 | TD-SUB-TWTERMS-LOG |
| REQ-PLAY-065 | Netflix 開始播放時的預設音軌照網頁版的規則（使用者要求，`handoff/USER-AUDIO-DEFAULT.md`，lead 決定 127，`wt/lead-build/audio-pref-sa-pm.md`，`docs/qa/NF-OBS-1219.md` 第 2 次租約第 29 項）。網頁版的觀察：第 1 次播放選 manifest 音軌清單的第 1 條。使用者換成另一種語言後，服務端依設定檔記住這個語言，之後同一部與另 1 部片的 manifest 都把這個語言排在第 1 條，播放器選它。規則：選 manifest `audio_tracks` 中第 1 條可以播放的一般音軌，照 manifest 的順序。不再只選第 1 條 `isNative` 的音軌。口述影像音軌（`trackType` 是 `ASSISTIVE`）不當預設，和現在相同。第 1 條沒有可以用的串流時，照順序選下一條。全部都沒有時才是錯誤。同一條音軌中的格式選擇不變。加密的規則照 REQ-DSN-017。本機不記住每部片或每個設定檔的音軌選擇，只照服務給的順序（網頁版相同）。播放中換音軌後，之後的進度回報（REQ-BRW-050）帶新音軌的 `audioTrackId` 與串流的 id，和網頁版相同，讓服務端記住選擇。服務端是從進度回報（例如 `event/1` 的欄位），還是從其他請求得知選擇 **[不確定]**。swe 先查網頁版用哪個請求回報選擇，在 issue 寫明。查不到時，pm 列成 NF-OBS-NEXT 的觀察項目。只送網頁版本身會送的請求與欄位（決定 74）。manifest 回應有沒有 `recommendedMedia.audioTrackId` **[不確定]**：預告的 manifest 有，正片的 manifest 沒有讀過。有而且和第 1 條不同時，swe 在 issue 說明，lead 決定用哪一個。開始播放時，log 印 1 行 `audio default lang=<語言> index=<清單中的序號> native=<yes 或 no>`，不印片名。 | (1) `cargo test` 用假的 manifest 檢查，全部通過：(a) 清單是 `ja`（`isNative` true）、`zh-TW`、`en`：選 `ja`。(b) 清單是 `zh-TW`（`isNative` false）、`ja`（`isNative` true）：選 `zh-TW`。(c) 第 1 條是口述影像，第 2 條是 `ko`：選 `ko`。(d) 第 1 條沒有可以用的串流，第 2 條是 `en`：選 `en`。(e) 播放中換音軌後，下一個進度回報的 `audioTrackId` 是新音軌的 id。(2) review 檢查：沒有新增記住音軌選擇的檔案或設定欄位。(3) 用 `tools/headless.sh` 播 1 部 Netflix 假資料或 lead 指定的內容：log 有 1 行 `audio default`，`index=0`。(4) qa 用租約，2 部有多條音軌的電影 A、B，每次播 10 秒以內，每次結束確認 license 已釋放：播 A，記下 `audio default` 的語言 X。把音軌換成另 1 種語言 Y，播 10 秒後離開。重播 A 與播 B：`audio default` 的語言是 Y。最後把 A 換回 X，播 10 秒後離開，再播 A 確認是 X，設定檔的狀態和開始前相同。重播時不是 Y：qa 記錄結果，交 lead 判斷，不算本條的選擇規則失敗。 | NF-AUDIO-PREF |

REQ-PLAY-056 是需求變更，來源是使用者要求（coordinator 轉達，issue #85 DEF-SUB-BG）與 pm 決定（`handoff/KICKOFF-pm.md`）。舊設計是每行白字加約 60% 的黑底（`docs/gui/spec.md`「加描邊或半透明底」）。本條目屬於 v0.3.0，不放進 `release/v0.2.0`。

參數名稱 `--sub-bg-opacity` 與 `NFVIEW_SUB_BG_OPACITY` 由 lead 定案。量測區與截圖的取得方法見 issue #85 的 lead 留言。截圖只用公開測試內容。播放中用選單調整不在本條目範圍。

全透明時，亮畫面上的字幕可能看不清。要不要加描邊或陰影，由 lead 評估 CPU 成本後決定，本條目不要求。

## 7. 音軌

| REQ-ID | 敘述 | 驗收條件 | 里程碑 |
|---|---|---|---|
| REQ-PLAY-060 | 使用者可從音軌選單選擇語言。選單列出內容提供的所有音軌。 | 用 Angel One 測試。打開音軌選單，項目和內容的音軌清單相同。選每個音軌 1 次。2 秒內 `track=` 變成該語言，而且 `rms_src` > -60 dBFS。 | G6 |
| REQ-PLAY-061 | 切換音軌時，播放位置不變，影音同步正確。 | 用 Angel One 測試。切換音軌 5 次。控制列時間和切換前相差小於 1 秒，同步誤差小於 50 ms。 | G6 |
| REQ-PLAY-062 | 內容只有 1 個音軌時，音軌選單只顯示該音軌。 | 用 Sintel 測試。選單只有 1 個項目，選取後播放不中斷。 | G5 |
| REQ-PLAY-063 | 換到下一集時，沿用目前這一集的音軌語言與字幕（使用者要求，`handoff/USER-NEXT-AUDIO.md`）。Netflix 與 Disney+ 都適用。換集的方式：倒數結束、「下一集」按鈕、`N`（REQ-UX-031、032、035），與播放畫面的選集面板（REQ-UX-023）。從詳細頁重新開始播放時，本機不沿用目前的音軌。Netflix 沿用服務端記住的語言，也就是 manifest 的音軌順序（REQ-PLAY-065，lead 決定 127，`wt/lead-build/audio-pref-sa-pm.md`）。本機不另外記住語言。Disney+ 照預設規則。音軌：用語言代碼比對，不用清單的序號。也比對音軌的種類：一般音軌只配一般音軌，口述影像音軌只配口述影像音軌。下一集有同語言、同種類的音軌時選它。同語言有多種格式（例如 5.1 與立體聲）時，格式照預設規則選。沒有時照預設規則選，播放不中斷。加密的規則照 REQ-DSN-017。DSN-AUDIO-PREF 加偏好語言清單後，沿用的語言放在清單的第 1 位。字幕：沿用目前的字幕語言與種類（一般字幕或聽障字幕）。目前字幕關閉時，下一集也關閉，強制字幕照 REQ-PLAY-051 顯示。下一集沒有這個語言時，照 REQ-PLAY-052 的預設規則。沿用的值優先於 `--sub-lang` 與 `OMNIPLAY_SUB_LANG`，因為這是使用者在播放中的選擇。台灣用語的開關照 REQ-PLAY-059，不在本條。**[待觀察]** 網頁版換集時字幕是不是也沿用（`handoff/NF-OBS-NEXT-pm.md` 第 14 項，Disney+ 併入 DSN-OBS-AUD）。觀察前照本條沿用。觀察結果不同時，sa 改字幕的部分，音軌的部分不變。每次換集，log 印 1 行 `next tracks audio=<語言> audio_match=<yes 或 no> subs=<語言 或 off> subs_match=<yes 或 no>`。 | (1) `cargo test` 用假的音軌與字幕清單檢查選擇，全部通過：(a) 目前 `ko`，下一集有 `en`、`ko`，預設是 `en`：選 `ko`。(b) 目前 `ko`，下一集沒有 `ko`：選預設，`audio_match=no`。(c) 目前是 `en` 一般音軌，下一集有 `en` 口述影像與 `en` 一般音軌：選一般音軌。(d) 2 集的音軌清單順序不同（`ko` 在第 1 集是第 2 條，在第 2 集是第 3 條）：選 `ko`。(e) 目前字幕關閉：下一集字幕關閉。(f) 目前字幕 `zh-Hant`，下一集有：選 `zh-Hant`。下一集沒有：照 REQ-PLAY-052。(g) 設 `--sub-lang en`，目前字幕 `zh-Hant`：下一集是 `zh-Hant`。(2) 用 `tools/headless.sh ./target/release/omniplay browse --fake tests/fixtures/browse`，假資料的影集播放有多條音軌的測試內容（沒有時 lead 在派工時指定內容與假資料）。第 1 集把音軌換成不是預設的語言，開 1 種字幕，用 `N` 換集：log 的 `next tracks` 是同 1 種語言，`audio_match=yes`，下一集的 `track=` 也是這個語言。用倒數結束與選集面板各重做 1 次，結果相同。(3) qa 用 Netflix 與 Disney+ 各 1 部影集：第 1 集把音軌換成不是預設的語言，用 `N` 換集。下一集開始 5 秒內，`track=` 是同 1 種語言，`rms_src` > -60 dBFS。 | PLAY-NEXT-AUDIO |

## 8. 快捷鍵

| REQ-ID | 敘述 | 驗收條件 | 里程碑 |
|---|---|---|---|
| REQ-PLAY-070 | 播放器支援下表的快捷鍵。 | 執行 `nfview test-play`，每個按鍵按 3 次。每次結果和表中動作相同。左方向鍵與右方向鍵屬於跳轉，在 G6 驗收。 | G5 |
| REQ-PLAY-071 | 選單開啟時，方向鍵與空白鍵只操作選單，不操作播放。 | 打開字幕選單，按上、下方向鍵與空白鍵。播放狀態、時間與音量不變。 | G5 |

| 按鍵 | 動作 |
|---|---|
| 空白鍵、`K` | 播放或暫停 |
| 左方向鍵、右方向鍵 | 往後或往前跳 10 秒 |
| 上方向鍵、下方向鍵 | 音量加或減 10% |
| `M` | 靜音或取消靜音 |
| `F` | 全螢幕或視窗模式 |
| `Esc` | 離開全螢幕；如果不是全螢幕，關閉選單 |
| `C` | 開啟或關閉字幕 |
| `Q` | 結束播放器 |

## 9. 錯誤訊息

| REQ-ID | 敘述 | 驗收條件 | 里程碑 |
|---|---|---|---|
| REQ-PLAY-080 | Netflix 回傳 E123（同時播放名額已滿）時，播放器顯示中文訊息。訊息說明原因（同時播放名額已滿）與動作（停止其他裝置上的播放，再按「重試」）。訊息文字見表下的「E123 訊息定稿」。使用者關閉視窗或按 `Q` 時，程序結束，license 已釋放。 | 執行 `NFVIEW_FAKE_E123=1 tools/headless.sh ./target/release/nfview play --fake`。畫面顯示 E123 訊息，文字和「E123 訊息定稿」完全相同。按 `Q`，程序結束。log 有 `license released`，或沒有取得 license。不設 `NFVIEW_FAKE_E123` 重新執行，10 秒內開始播放。選做：qa 用真實帳號在名額已滿時執行 `nfview play <id>`，結果相同。 | G7 |
| REQ-PLAY-081 | 網路中斷時，播放器重試 3 次。3 次都失敗時，暫停並顯示訊息。 | 設 `NFVIEW_INJECT_NET_ERR=20:30`，播放測試內容。log 有 3 次重試，接著畫面暫停並顯示網路中斷訊息。 | G6 |
| REQ-PLAY-082 | 網路恢復後，使用者可從暫停位置繼續播放。 | 接續 REQ-PLAY-081。注入的失敗時段結束後，按播放鍵。5 秒內從暫停位置恢復播放。 | G6 |
| REQ-PLAY-083 | CDM 解碼錯誤時，播放器跳過該 fragment 並記錄次數。連續 3 個 fragment 失敗時，停止播放並顯示訊息。 | 用測試建置注入解碼錯誤。1 次錯誤時播放繼續，log 記錄次數。連續 3 次錯誤時播放停止，畫面顯示訊息。 | G3 |
| REQ-PLAY-084 | 錯誤訊息使用中文，說明原因與使用者能做的動作。訊息不含金鑰、cookie 或 token。 | 觸發 REQ-PLAY-080 到 REQ-PLAY-083 的錯誤。每則訊息有原因與動作。用 `rg` 搜尋訊息文字，沒有金鑰或 cookie 內容。 | G7 |
| REQ-PLAY-085 | E123 訊息畫面有「重試」按鈕。使用者按「重試」後，播放器在同一個程序內重新取得 license。 | 執行 `NFVIEW_FAKE_E123=1 tools/headless.sh ./target/release/nfview play --fake`，出現 E123 訊息後按「重試」。從 log 的 `[play] retry after E123 (attempt n)` 起算，10 秒內開始播放。判定看同一個 attempt 的 `[play] playing after retry (attempt n)` 行，`start_ms` ≤ 10000。「重試」按鈕有 10 秒的防連按間隔。按鍵到重試送出的等待時間不計入。log 中前一次的 license 只釋放 1 次。選做：qa 用真實帳號在名額已滿時執行 `nfview play <id>`，關閉其他裝置的播放後按「重試」，結果相同。 | G7 |
| REQ-PLAY-086 | 播放器呼叫 CDM 的 4 個非同步函式（設定 service certificate、建立 session、更新 license、關閉 session）時，CDM 10 秒內沒有回應，播放器回報 `CDM timeout` 錯誤，不卡住。CDM 的呼叫本身不回來時也一樣。設定 service certificate 前，播放器先檢查輸入。第 1 個 byte 不是 `0x0a`（`SignedDrmCertificate` 的 field 1）時，例如整包 `SignedMessage`，回報格式錯誤，不呼叫 CDM，也不自動取出 field 2（lead 決定 76）。錯誤訊息寫輸入的種類與位元組數，例如 `service certificate format: SignedMessage type 5, 714 bytes (need field 2)`。逾時後，播放器不再使用這個 CDM 實例。錯誤時畫面照 REQ-PLAY-084 顯示原因與動作，`Q` 與關閉視窗仍然有效。log 只寫輸入的種類與位元組數，不寫 certificate 或 license 的內容。 | (1) `cargo test` 用不回應的假 CDM 呼叫（60 秒才回來）檢查 4 個函式：每個在 10～12 秒內回報 `CDM timeout`。(2) 執行 `NFVIEW_HLS_RAW_CERT=1 timeout -s TERM 90 tools/headless.sh ./target/release/omniplay test-hls cenc 30`。這個變數只有 `test-hls` 讀，讓它把整包 `SignedMessage` 交給設定 service certificate。15 秒內 log 有格式錯誤的訊息，寫出種類與位元組數，畫面顯示錯誤訊息。按 `Q`，10 秒內程序結束，結束碼不是 124。(3) 不設變數重做 (2)，結果和 REQ-DSN-023 相同：10 秒內出現畫面。(4) review 檢查程式碼：4 個函式都有時限，log 沒有 certificate 與 license 的內容。 | DEF-CDM-CERT-BLOCK |
| REQ-PLAY-087 | 開視窗播放的 `test-*` 指令（例如 `test-play`、`test-hls`）播放失敗時，畫面顯示錯誤訊息，stderr 印同一則訊息，程序在 5 秒內自己結束，結束碼 1。`[秒數]` 沒有播到也一樣。結束前照 REQ-PLAY-090 釋放 license。使用者指令（`play`、`browse`）失敗時，行為不變：訊息畫面留著，等使用者關閉。 | (1) 執行 `NFVIEW_INJECT_DECODE_ERR=5,6,7 timeout -s TERM 90 tools/headless.sh ./target/release/omniplay test-play 60`。log 有 REQ-PLAY-083 的停止訊息，5 秒內程序結束，結束碼 1，stderr 有同一則訊息。(2) `omniplay --help` 開發用段列出的每個開視窗播放的 `test-*` 指令，都用同一個變數重做 (1)，結果相同。指令不支援這個變數時，把同一個變數接到該指令，不新增其他變數（lead 決定 76）。(3) 不設變數執行 `tools/headless.sh ./target/release/omniplay test-play 20`，20 秒後結束，結束碼 0。(4) 執行 `NFVIEW_FAKE_E123=99 tools/headless.sh ./target/release/omniplay play --fake`（lead 決定 76）。30 秒後程序仍在執行，畫面停在 E123 訊息。按 `Q`，程序結束。(5) `tools/regress.sh` 全部 PASS。 | DEF-TEST-EXIT |

REQ-PLAY-080 在 v0.2.0（任務 G7-PLAY）的行為是顯示訊息後結束，動作是「關閉其他裝置的播放後，重新執行指令」。v0.3.0 起畫面有「重試」按鈕，訊息的動作改成指向按鈕（任務 DEF-E123-MSG）。訊息文字由 lead 定稿（`handoff/KICKOFF-lead.md`）。本條目寫的是 v0.3.0 起的行為。v0.2.0 的 rc 沒有 `NFVIEW_FAKE_E123`，所以 v0.2.0 不要求本條目的 rc 實測。

REQ-PLAY-085 屬於 v0.3.0（任務 G7-RETRY），和 B3-PLAY 一起實測。來源是 pm 決定（`handoff/KICKOFF-pm.md`）。

E123 訊息定稿：

> 同時播放的名額已滿（E123），無法播放。請停止其他裝置上的播放，再按「重試」。名額可能要幾分鐘才會釋放。仍然顯示這則訊息時，請再按一次「重試」。

REQ-PLAY-080、085 的必做驗收用 `NFVIEW_FAKE_E123=<n>` 注入。測試內容的前 `<n>` 次授權請求直接回傳 E123，不送請求到 Netflix。注入涵蓋 E123 之後的訊息、結束、license 狀態與重試。注入不涵蓋「播放器把 Netflix 真正的 E123 回應解析成 E123」這一段，它用真實帳號的選做項目驗證。選做項目由使用者確認串流上限後，lead 排程。來源是 lead 決定 52。

## 10. 結束時釋放 license

| REQ-ID | 敘述 | 驗收條件 | 里程碑 |
|---|---|---|---|
| REQ-PLAY-090 | 關閉視窗、按 `Q`、Ctrl-C 或收到 SIGTERM 時，播放器先送 license release，再結束。 | qa 用每種方式各結束 1 次。每次結束後立刻執行 `nfview play <id>`，不出現 E123。按 Ctrl-C 後，在 release 期間再按 1 次 Ctrl-C。播放器印提示，log 仍有 `license released` 後才結束，結束碼 130。這一項屬於 v0.3.0（任務 DEF-NFVIEW-CTRLC2）。 | G7 |
| REQ-PLAY-091 | 播完一集後，播放器送 license release。 | qa 播完 1 集，立刻再播同一集。不出現 E123。 | G7 |
| REQ-PLAY-092 | license release 失敗時，播放器把失敗寫進 log，再結束。log 不含 license 內容。 | qa 設 `NFVIEW_INJECT_NET_ERR=60:600:msl` 播放，在第 70 秒關閉視窗。程序在 10 秒內結束，log 有 release 失敗紀錄。 | G7 |

## 11. 效能

量測方法：`tools/measure.sh`，同一集、1080p、播放中量 60 秒。CPU 以單核 = 100% 計。

| REQ-ID | 敘述 | 驗收條件 | 里程碑 |
|---|---|---|---|
| REQ-PLAY-100 | 測試內容 1080p 播放時，CPU 平均 40% 以下，記憶體 PSS 平均 300 MiB 以下。 | 執行 `tools/measure.sh '^\./target/release/nfview test-play' 60`。`test-play` 帶 90 秒以上，確保量測期間都在播放。avg CPU ≤ 40%，avg PSS ≤ 300 MiB。 | G3 |
| REQ-PLAY-101 | Netflix 1080p 播放時，CPU 與記憶體達到 REQ-PLAY-100 的數值。 | qa 執行 `tools/measure.sh '^\./target/release/nfview play' 60`。avg CPU ≤ 40%，avg PSS ≤ 300 MiB。 | G7 |
| REQ-PLAY-102 | 播放 60 秒內，丟棄的畫面少於 1%。 | 播放測試內容 60 秒，讀取 log 的丟棄張數與總張數。丟棄張數 ÷ 總張數 < 1%。 | G3 |
| REQ-PLAY-103 | 已解碼畫面佇列最多 8 張，影片片段佇列最多 2 個 fragment，音訊 PCM 最多 1 秒。 | 用 debug log 印出佇列長度，播放 60 秒。最大值不超過上限。 | G3 |

## 12. 安全界線

| REQ-ID | 敘述 | 驗收條件 | 里程碑 |
|---|---|---|---|
| REQ-PLAY-110 | 播放器不取出、不印出、不儲存內容金鑰。 | review 審查 diff，沒有讀取或輸出金鑰的程式碼。播放後用 `rg` 搜尋 log 與 stderr，沒有金鑰內容。 | G3 |
| REQ-PLAY-111 | 加密內容的影片只走 CDM `DecryptAndDecodeFrame`。播放器不讓 CDM 只解密影片，不繞過 license 規則。Netflix 與 Sintel 都是加密內容。沒有加密的內容另見 REQ-CLR-001～007。其他平台的受保護播放管線另見 REQ-XPL-021（lead 決定 55）。 | review 審查 diff，影片路徑只呼叫 `DecryptAndDecodeFrame`。 | G3 |
| REQ-PLAY-112 | 解碼後的畫面與解密後的音訊只留在本程序記憶體中。播放器不寫檔，不經管線送到其他程序。 | 播放 60 秒時執行 `ls -l /proc/<pid>/fd`。除了 GPU、音訊裝置、網路連線與 log，沒有開啟的檔案或管線。 | G3 |
| REQ-PLAY-113 | 程式執行期間，只有 3 個目錄會出現新檔案：`~/.config/nfplay/`（cookie、MSL 金鑰）、`$XDG_DATA_HOME/nfplay/cdm/`（CDM 裝置憑證，只在第一次佈建時寫入）、`$XDG_CACHE_HOME/omniplay/posters/`（海報圖片，第二階段；TD-RENAME-DIRS 之前是 `nfview/posters/`，lead 決定 99）。 | 播放前建立時間戳記檔，播放 60 秒後執行 `fd --newer <時間戳記檔> . ~ /tmp`。結果只有這 3 個目錄的檔案。海報目錄的檔案依 REQ-BRW-071 檢查。0.4.0 起另加 2 個目錄，見 REQ-MSV-063。目錄改用 omniplay 名稱，見 REQ-CLI-054。 | G7 |
| REQ-PLAY-114 | log 不含 cookie、MSL 金鑰與內容金鑰。 | qa 播放 1 集後，用 cookie 名稱與 MSL 欄位名稱搜尋 log。0 筆結果。 | G7 |
| REQ-PLAY-115 | 介面不使用 Netflix 的商標、logo 與品牌配色。 | review 檢查介面截圖與資源檔。沒有 Netflix 字樣、logo 或品牌紅色。 | G5 |

## 13. 音訊輸出與時鐘

| REQ-ID | 敘述 | 驗收條件 | 里程碑 |
|---|---|---|---|
| REQ-PLAY-123 | 送到音訊裝置的樣本值在 -1.0 到 1.0 之間。 | 執行 `nfview test-play`。統計行印出限幅後送到裝置的 peak，值 ≤ 1.0。 | G3 |
| REQ-PLAY-124 | 內容沒有音軌，或音訊裝置無法開啟時，播放器改用系統單調時鐘播放影片。 | 執行 `NFVIEW_NO_AUDIO=1 nfview test-play 60`。log 每 5 秒的播放時間和牆鐘相差都小於 0.5 秒。 | G3 |

REQ-PLAY-120～122 依 lead 決定刪除（元件技術驗收，由 G2-AUDIO 交接單負責）。編號不重用。
