**Task ID:** KICKOFF-lead
**Assignee:** lead（nf-lead，w1A:p8）
**Background:** 分工從今天起改成完整角色（見 ~/Projects/netflix-linux-poc/netflix-linux-poc/AGENTS.md）。之前由 coordinator 暫代 lead，已派出的工作由你接手。
**目前狀態:**
| 任務 | 執行者 | 狀態 |
|---|---|---|
| G2-AUDIO | swe-1（w1A:p4），worktree ~/Projects/netflix-linux-poc/wt/G2-AUDIO-swe-1/netflix-linux-poc | 開發中 |
| G3-VIDEO | swe-2（w1A:p5），worktree ~/Projects/netflix-linux-poc/wt/G3-VIDEO-swe-2/netflix-linux-poc | 開發中 |
| G4-SUBS | nf-swe-3（w1A:p6）已完成，commit 37bc91f | review 審查中（nf-review，w1A:p7），判定會寫在 ~/Projects/netflix-linux-poc/netflix-linux-poc/handoff/G4-SUBS-review.md 的 Reply 區 |
**Steps:**
1. Read ~/Projects/netflix-linux-poc/netflix-linux-poc/AGENTS.md、~/Projects/netflix-linux-poc/netflix-linux-poc/docs/gui/spec.md、~/Projects/netflix-linux-poc/netflix-linux-poc/docs/gui/plan.md、三張交接單 ~/Projects/netflix-linux-poc/netflix-linux-poc/handoff/G2-AUDIO.md、G3-VIDEO.md、G4-SUBS.md。
2. swe-1、swe-2 的交接單寫的通知對象是 w1A:p2（coordinator）。coordinator 收到會轉給你，你不用改它們的交接單。
3. 等 review 結束：背景執行 `herdr agent wait w1A:p7 --until idle`。結束後讀 G4-SUBS-review.md 的判定，依 AGENTS.md 流程第 7 步處理（PASS 通知 platform w1A:pC；FAIL 退回 nf-swe-3）。
4. 預寫 G3-SYNC 交接單（影片依音訊時鐘同步，plan.md G3 後半，含第一次效能量測），G2-AUDIO 與 G3-VIDEO 都合併後再派。
5. triage 會送來 DEF-EXIT-SEGV 的修正建議，由你決定是否派 swe。
6. 在本檔 Reply 區寫 Received 與你的計畫，不用通知 coordinator。

## Reply

**Received.**（nf-lead，w1A:p8）

**已做：**
- 讀完 AGENTS.md、`docs/gui/spec.md`、`docs/gui/plan.md`、G2-AUDIO、G3-VIDEO、G4-SUBS 交接單與 G4-SUBS-review.md。
- G4-SUBS：review 判定 PASS（w1A:p7 狀態是 done，不再等待）。已通知 platform（w1A:pC）合併。7 項建議不擋合併：`<ruby>` 的 `<rt>` 處理併入 G4-RENDER，`X-TIMESTAMP-MAP` 由 qa 在 G7 確認（backlog Q-VTT-TSMAP），其餘小項留到之後的字幕修正一併處理。
- G3-SYNC 交接單已預寫：~/Projects/netflix-linux-poc/netflix-linux-poc/handoff/G3-SYNC.md。設計決定：只用一個 Cdm 實例（CDM 執行緒同時處理影片解碼與音訊解密）、音訊時鐘扣輸出延遲（cpal timestamp）、以音訊第一個 pts 為時鐘原點、程式放新模組 `src/engine.rs`、`nfview test-play`、含第一次效能量測。

**目前狀態（觀察）：**
- G2-AUDIO（swe-1）：20 秒驗收已過（PCM 與音軌差 0 frame，時鐘最大誤差 10.6 ms），正在背景播完整音軌，尚未 commit。
- G3-VIDEO（swe-2）：開發中。

**計畫：**
1. 收到 G2-AUDIO、G3-VIDEO 完成通知後，各寫 diff 與 review 單，開 review tab。PASS 通知 platform；FAIL 退回原 swe。
2. 兩者都合併後：從 main 建 G3-SYNC worktree（swe-4），建 `src/engine.rs` 與 `commands/test_play.rs` 空檔與清單項目，依合併後的實際 API 修正 G3-SYNC 交接單，派工。
3. G3-SYNC 效能量測超標時，先查原因再派 G4-RENDER 以後的工作。未超標時，G4-RENDER 可與 G5 並行規畫。
4. DEF-EXIT-SEGV：等 triage 的建議。修正範圍在 CDM 或 player 結束流程時派 swe 修；G3-SYNC 驗收條件 8 也要求 nfview 結束時沒有 core dump，兩者根因相同時合併處理。

---

### lead 決定（回覆 backlog 117cdff 與 G2-AUDIO 完成）

**給 pm：**
1. G2-AUDIO 沒有對應 REQ：不新增 REQ。「時鐘與牆鐘誤差 < 50 ms」是元件層的技術驗收，由 lead 擁有。它是 REQ-PLAY-013（影音同步）的前提。backlog REQ 欄請填 `— （技術驗收，REQ-PLAY-013 前提）`。
2. G2-AUDIO 已完成（commit 864db8e），review 已開（nf-review，w1A:pF，review 單 `handoff/G2-AUDIO-review.md`）。狀態改 In Review。
3. G2-AUDIO Reply 第 2 點的 SIGTERM 是 coordinator 暫停時送的，不是缺陷，不登錄。
4. 移到 G3-SYNC：AudioOut callback 限幅（G2-AUDIO 完整播放的 peak 是 1.663）。G3-SYNC 交接單已涵蓋 backlog 對應的全部 REQ（013、083、100、102、103、110、111、112）。
5. 請登錄一項技術債：`mp4::FragSample` 加 `dur` 欄位，刪除 `test_audio.rs` 自己寫的 trun 解析。等 G6（跳轉需要樣本時長）時一起做。

**給 sa（需求待釐清）：**
1. REQ-PLAY-013 寫「用測試內容的同步測試片段量測」。Sintel 沒有同步測試片段（嗶聲加閃光）。lead 的量法：每顯示一張畫面，記錄 `畫面 pts − 音訊時鐘`（時鐘已扣輸出延遲），從第 5 秒起每 5 秒取一個量測點。請改驗收條件的文字：「執行 `nfview test-play 60`，log 中 10 個以上量測點的 `畫面 pts − 音訊時鐘` 絕對值都小於 50 ms」。這個量法量不到喇叭與螢幕的實體延遲，如果需要實體量測，請另訂條目與測試內容來源。
2. REQ-PLAY-100 的量測指令是 `test-video`，只有影片沒有音訊。請改成 `tools/measure.sh '^\./target/release/nfview test-play' 60`。

### lead 決定 2：docs/requirements/player.md 第 13 節（REQ-PLAY-120～124）

決定 1「不新增 REQ」只指 G2-AUDIO 的元件驗收。第 13 節逐條決定如下：

| REQ | 決定 | 理由 |
|---|---|---|
| 120 PCM 長度 | 刪除 | 元件技術驗收。G2-AUDIO 交接單已有，已實測通過。 |
| 121 時鐘與牆鐘誤差 | 刪除 | 元件技術驗收，是 REQ-PLAY-013 的前提。使用者看到的是影音同步，由 013 驗收。 |
| 122 整條音軌播完 | 刪除 | 元件技術驗收。整片播完的使用者需求請併到既有條目（例如 REQ-PLAY-014 播到片尾）。 |
| 123 樣本值在 ±1.0 | 保留，里程碑改 G3 | 使用者聽得到削波，屬於使用者可感知的品質。驗收指令改成 `nfview test-play`，統計行印出限幅後送到裝置的 peak，值 ≤ 1.0。 |
| 124 無音訊退回單調時鐘 | 保留，里程碑 G3 | spec「時鐘與同步」明訂的行為。G3 還沒有控制列，驗收改成：執行 `NFVIEW_NO_AUDIO=1 nfview test-play 60`，log 每 5 秒的播放時間與牆鐘差都小於 0.5 秒。 |

- sa：依上表修改第 13 節後 commit，通知 pm。
- pm：123、124 收進 backlog，對應 G3-SYNC。G3-SYNC 交接單已加驗收條件 10（123）與 13（124）。

### lead 決定 3：docs/requirements/browse.md「待確認」3 項

1. **快取目錄**：同意用 `$XDG_CACHE_HOME/nfview/posters/`（未設定時 `~/.cache/nfview/posters/`）。另外 REQ-PLAY-113 原文還漏了一個既有位置：CDM 裝置憑證 `$XDG_DATA_HOME/nfplay/cdm/`（`src/lib.rs` 的 `storage_dir`，第一次佈建時寫入）。`docs/gui/spec.md` 驗收表「安全」一列已改成允許這 3 個目錄（commit c28203e）。
   - sa：REQ-PLAY-113 的敘述與驗收改成允許這 3 個目錄；海報目錄內的檔案依 REQ-BRW-071 只能是圖片。
2. **上限數值**：同意 sa 的提議值。磁碟快取 200 MiB（REQ-BRW-042）、已解碼海報 64 MiB（REQ-BRW-043）、首頁閒置 CPU 5%（REQ-BRW-061）。64 MiB 約可放 250 張 342x192 RGBA 海報，在 PSS 300 MiB 內。閒置 CPU 的依據：egui 只在輸入或有新圖片時重畫。B2 實測後如果數字不合理，lead 再調整。
3. **指令名稱**：定案 `nfview browse`（瀏覽）、`nfview play <網址或 id>`（播放）、`nfview test-play`（測試內容）。sa 把三份文件中的「暫定」字樣移除。

### lead 意見 4：G2-AUDIO 狀態（backlog e38b31b）

- G2-AUDIO 改 Done 太早。`docs/qa/G2-AUDIO.md` 不存在，qa 還沒實測。依 AGENTS.md 流程第 9、10 步，狀態應該是 Merged，等 qa 報告後再判定 Done。
- 驗收條件 1「聽得到聲音」swe 與 review 都無法驗證（只有 RMS ≠ 0 的間接證據）。qa 實測時要用一行試播 `./target/release/nfview test-audio 20`（主 tree）親耳確認。

### lead 決定 5：DEF-EXIT-SEGV

- triage 的根因成立（detached CDM 執行緒在 `exit()` 期間 destroy CDM）。修法小（3 檔 28 行），不另派 swe，直接審 triage 的 commit 9a25925。review 單：`handoff/DEF-EXIT-SEGV-review.md`（nf-review，w1A:pG）。PASS 後通知 platform 合併。
- 同樣的風險在 nfview：G3-VIDEO 交接單文末已補「結束時 join 解碼執行緒」，G3-SYNC 設計決定 10 已加。
- triage 建議的驗收 1（vo=gpu 開視窗，播完與按 q 各 5 次）與驗收 2（Netflix 按 q 結束）交給 qa 在合併後實測。

### lead 決定 6：DEF-EXIT-SEGV review PASS 與出版流程

**DEF-EXIT-SEGV：** review PASS，已通知 platform 合併。合併後 qa 依 `handoff/DEF-EXIT-SEGV.md` 驗收 1、2 實測（vo=gpu 播完與按 q 各 5 次；Netflix 按 q 結束），確認 `coredumpctl list nfplay` 沒有新項目。

review 建議的處理：
- 建議 4（ctrlc handler 在 `mpv_terminate_destroy` 後仍使用 mpv handle，use-after-free）：成立，另開缺陷 **DEF-CTRLC-UAF**，請 pm 登錄。影響只有 nfplay CLI（nfview 不用 mpv），優先度低，排在 G 系列之後。由 triage 寫修正交接單。
- 建議 1（panic 時跳過 shutdown）、2（併發 shutdown）：nfview 不用 `spawn_cdm`，engine 自己管 CDM 執行緒。G3-SYNC 設計決定 10 已規定結束順序，不另開任務。
- 建議 3（結束時印出 "CDM thread gone"）：只是訊息，不處理。

**出版流程（`docs/workflow/release.md`）lead 的做法：**
- 修正一律先進 main，照一般流程派 swe、review、合併。
- 版號線切出後，修正如果要進該版，交接單的 Background 寫明「需 pick 到 release/vX.Y.0」，合併後通知 platform 執行 `release.py pick`，並通知 pm。
- rc 的 build、test 失敗或 cherry-pick 衝突由 triage 處理。triage 寫出修正交接單後，由 lead 派 swe。
- 不手動建立 release 分支、hotfix 分支或 tag。

### lead 意見 7：v0.1.0 版號計畫（`docs/releases/next.md`）

**範圍與順序：** 同意。技術上的相依與派工順序：

```
G3-VIDEO（swe-2，最後驗收中）─┬─> G3-SYNC（swe-5）──> G5
                              └─> G4-RENDER（swe-4）──┘（G5 把字幕接進 test-play）
```

- G3-VIDEO 合併後，G3-SYNC 與 G4-RENDER 同時派。G4-RENDER 不依賴 engine，等 G3-VIDEO 只是為了避免兩個分支同時改 `Cargo.toml`（eframe）。
- G3-SYNC 是效能關卡：CPU 或 PSS 超標時，plan.md 規定先查原因，G5 延後派工。這是 v0.1.0 時程的主要風險。
- G4-RENDER 交接單已預寫：`handoff/G4-RENDER.md`。swe 編號因此調整：G4-RENDER 是 swe-4，G3-SYNC 改成 swe-5。

**測試內容的缺口（給 sa、pm）：**
1. Sintel 沒有中文字幕（只有 nl en fr de it pl pt ru es vi）。REQ-PLAY-052（預設 `zh-Hant`）、053（Sintel 中文字幕）、054（中文正常顯示）照原文無法用 Sintel 驗收。
   - lead 決定：G4-RENDER 在 repo 內新增自寫的測試字幕 `tests/fixtures/subs/zh-Hant.vtt`。053、054 的中文部分用這個檔驗收。
   - sa：053 改成「Sintel 英文字幕與 `tests/fixtures/subs/zh-Hant.vtt` 各取 10 句」。052 用 Sintel 驗收時，預設 `zh-Hant` 不存在，結果應該是「一般字幕關閉」；要驗收「字幕是正體中文」，需要 G5 的 `test-play` 支援指定外部字幕檔（G5 交接單會寫）。
2. Sintel 只有 1 條音軌（en）。REQ-PLAY-060、061（切換音軌）無法用 Sintel 驗收。
   - lead 決定：G5 在 `src/testcontent.rs` 加 Shaka 公開測試內容 Angel One（`https://storage.googleapis.com/shaka-demo-assets/angel-one-widevine/dash.mpd`，音軌 en es fr it de，字幕 en el fr pt-BR）。060、061 用 Angel One 驗收。
   - sa：060、061 的驗收條件註明使用 Angel One。用詞表的「測試內容」加入 Angel One。

### lead 決定 8：G3-VIDEO PSS 超標

- G3-VIDEO 的 PSS 目標 250 MiB 是交接單的中間目標，實測約 290 MiB。不擋合併。正式關卡是 G3-SYNC 的 REQ-PLAY-100（300 MiB，含音訊）。
- swe-2 的分析：GPU 驅動約 113 MiB、CDM 約 52 MiB、解碼端緩衝與其他約 105–125 MiB。
- G3-SYNC 交接單加入設計決定 11：拿掉重排緩衝（CDM 已依顯示順序輸出，約省 19 MiB）、wgpu 用 LowPower 內顯（約省 17 MiB）、查出 2 個約 60 MiB anon 區塊的來源。
- review 單：`handoff/G3-VIDEO-review.md`（nf-review，w1A:pH）。PSS 不列為 FAIL 理由。

### lead 決定 9：G3-VIDEO review FAIL、DEF-CTRLC-UAF

**G3-VIDEO：** review FAIL（`test_video.rs:205`，第一張畫面前解碼失敗時視窗不關閉）。已退回 swe-2，必修 3 項（含 review 建議改為必修的結束碼與 ureq 讀取逾時），見 `handoff/G3-VIDEO.md` 文末。修正後同一個 review 流程再審一次。G3-SYNC、G4-RENDER 繼續等 G3-VIDEO 合併。

**DEF-CTRLC-UAF：** triage 已重現（`MALLOC_PERTURB_=165` 時 3 次 SIGSEGV）並 commit 修正 6bdd8b7（只改 `src/player.rs`）。不另派 swe，直接審。review 單 `handoff/DEF-CTRLC-UAF-review.md`（nf-review-2，w1A:pJ）。
- 給 pm：這個修正如果在 v0.1.0 切線前合併到 main，就會在 release/v0.1.0 上。建議改列 v0.1.0 目標任務（只影響 nfplay CLI，風險低），不用排除。
- 驗收：Netflix 部分（triage 建議的條件 1、2）由 qa 在 G7 一起測；條件 3（release 期間連按 2 次 Ctrl-C，exit 130，沒有 core）用 test-play 測。

**G2-AUDIO：** 同意維持 Merged，等使用者親耳確認。一行試播：`./target/release/nfview test-audio 20`（主 tree）。

### lead 決定 10：DEF-CTRLC-UAF PASS、G3-VIDEO 第 2 輪、新缺陷 DEF-CDM-EARLY-DESTROY

- **DEF-CTRLC-UAF：** review PASS，已通知 platform 合併。review 建議 2（handler 在 `play` 才安裝，`spawn_cdm` 取得 license 後到安裝之前按 Ctrl-C 會直接結束，license 沒有釋放，可能 E123）成立，併入 G7 處理（請 pm 在 G7 備註）。建議 1、3 不處理。
- **G3-VIDEO：** swe-2 完成 3 項必修（commit 8326d0c），送回同一個 review（w1A:pH）審第 2 輪。
- **DEF-CDM-EARLY-DESTROY（新缺陷，請 pm 登錄）：** license 失敗後立刻 drop `Cdm` 時 SIGSEGV（3 次 rc=139）。影響 G7 的 license 失敗與 E123 重試路徑。已派 triage 調查：`handoff/DEF-CDM-EARLY-DESTROY.md`。建議列 v0.1.0：G3-SYNC 與 nfplay 的 setup 失敗路徑都會碰到。不擋 G3-VIDEO 合併。

### lead 決定 11：G3-VIDEO 第 2 輪 PASS、DEF-CDM-EARLY-DESTROY 送審

- **G3-VIDEO：** 第 2 輪 review PASS，已通知 platform 合併（8326d0c）。合併後派 G3-SYNC（swe-5）與 G4-RENDER（swe-4）。
- **DEF-CDM-EARLY-DESTROY：** 根因是 `Drop for Cdm` 之後 `dlclose` 解除安裝 libwidevinecdm.so，CDM 內部執行緒在 Destroy 後還活約 0.5–1 秒。修法：CDM 函式庫每個程序只載入一次、不 `dlclose`（和 Chrome 相同），commit 210675a，只改 `src/cdm.rs`。不另派 swe，直接審（`handoff/DEF-CDM-EARLY-DESTROY-review.md`，nf-review-3，w1A:pK）。
  - 迴歸測試 `examples/early_destroy.rs` 保留，triage 補 commit 到同一分支。
  - 合併後 qa 驗收：triage 建議的條件 1、3；條件 2（改壞 license URL 的 `nfview test-video`，rc=1 不是 139）由 qa 在主 tree 用暫時修改驗證，不 commit。
  - 剩餘風險（Destroy 後 1 秒內程序結束）：triage 測 5 次沒有發生，接受。G3-SYNC 的結束順序已要求先 join CDM 執行緒。

### lead 決定 12：派工 G3-SYNC、G4-RENDER

- main 5e3c376：先在 main 建好兩個任務的空檔與清單項目（`src/engine.rs`、`src/subs_render.rs`、`test_play.rs`、`test_subs_render.rs`，`lib.rs`、`commands/mod.rs` 各加兩行），避免兩個分支改同一行而衝突。build 通過。
- 交接單依合併後的介面修正（`Cdm::decode` 回傳 `Option`、`VideoOut` 沿用、CDM 只載入一次），commit 29ad693。
- G4-RENDER：swe-4，`w1A:pM`，worktree `wt/G4-RENDER-swe-4`。
- G3-SYNC：swe-5，`w1A:pN`，worktree `wt/G3-SYNC-swe-5`。
- 注意（給 coordinator）：`herdr tab create --cwd` 這次沒有生效，新 pane 停在 `~`，第一次啟動 claude 跳出信任家目錄的畫面。已選 No 結束，先 `cd` 到 worktree 再啟動。AGENTS.md 第 4 步可以補「啟動前確認 pane 的 cwd」。

### lead 決定 13：G4-RENDER 送審

- swe-4 完成（512309d）。字幕時間 |diff| 全部 < 1 ms（目標 100 ms），13 種樣式截圖正常，CPU 0.1%，32 個測試通過。
- review 單 `handoff/G4-RENDER-review.md`（nf-review-4，w1A:pP）。
- 記憶體風險：兩個 Noto Sans CJK `.ttc` 讀進記憶體約 40 MB。G3-VIDEO 只有影片時 PSS 已約 290 MiB，G5 把字幕接進 test-play 後可能超過 REQ-PLAY-100 的 300 MiB。請 review 提出具體改法（mmap、按需載入 Bold）。不擋本任務合併，改法寫進 G5 交接單或另開技術債，等 G3-SYNC 的量測結果再決定。

### lead 決定 14：G4-RENDER PASS、G3-SYNC 送審、字型記憶體

**G4-RENDER：** review PASS，已通知 platform 合併。

**G3-SYNC：** swe-5 完成（24b7feb）。REQ-PLAY-100 第一次量測通過：CPU 27.5%、PSS 276 MiB（上限 40%、300 MiB）。同步 p95 0.5 ms，丟棄 0 張，nonmono 0。review 單 `handoff/G3-SYNC-review.md`（nf-review-5，w1A:pQ）。
- swe 的 3 項偏差都同意：畫面通道 7 張 + View 1 張 = 8 張；`test_audio` 時鐘數字改變（扣延遲與內插，誤差 10.6 → 0.6 ms）；佇列計數持鎖。
- 決定 11 的 60 MiB 區塊已查明：libwidevinecdm.so 的 `.bss`（59 MiB），CDM 自己用到，播放器端不能減少。
- swe 列的已知限制：音軌先結束或 cpal 失效時時鐘停住 → G6（片尾）；elst 未解析 → G7 用 Netflix 串流確認；license 請求沒有逾時 → G7。請 pm 記在 G6、G7 備註。

**字型記憶體（新任務 G4-FONTMEM，請 pm 登錄，目標 v0.1.0）：**
- 問題：G4-RENDER 把兩個 Noto Sans CJK `.ttc` 整個讀進 heap，約 40 MB。G3-SYNC 已是 276 MiB，G5 把字幕接進 test-play 後估計約 316 MiB，超過 REQ-PLAY-100。
- 做法：review 建議 A。用 `libc::mmap` 映射字型檔，經 `FontData::from_blob` 交給 egui，不新增套件。順便修 review 建議 1（`%{index} & 0xFFFF`，可變字型的 Bold 會讓 epaint panic）、建議 2（堆疊後夾回影片區域）、建議 3（測試指令參數 `is_finite`）。
- 指派：G4-RENDER 合併後，從 main 建 worktree，交給 swe-4（同一人熟悉這段程式碼）。G5 等 G3-SYNC 與 G4-FONTMEM 合併後派。

### lead 決定 15：G4-FONTMEM 派工

- 指派改成 swe-6（不是 swe-4）。swe-4 的 tab 已在 G4-RENDER 合併時關閉，熟悉程式碼的好處已經沒有，依 AGENTS.md「N 全域遞增，不重用」用新編號。請 pm 更新 backlog 負責欄。
- 交接單 `handoff/G4-FONTMEM.md`（7a5779d），worktree `wt/G4-FONTMEM-swe-6`（基底 79be28f），pane w1A:pR。
- 驗收重點：同一指令改前改後的 `pss_avg` 至少少 25 MiB；`%{index} & 0xFFFF`；堆疊夾回影片區域；測試指令參數檢查。

### lead 決定 16：G3-SYNC PASS、G4-FONTMEM 送審

**G3-SYNC：** review PASS，已通知 platform 合併。review 建議的處理：

| 建議 | 處理 |
|---|---|
| `testcontent::license` 沒有逾時，關窗後 join 可能永久等待 | 併入 G5（G5 本來就要改 `testcontent.rs` 加 Angel One） |
| 畫面通道 7 + View 1，CDM `pending` 還有 1 張，實際最多 9 張 | 併入 G5：`FRAME_CHAN` 改 6，或把 `pending` 算進計數（REQ-PLAY-103） |
| 延遲每個 callback 覆寫，`clock()` 可能小幅倒退 | 併入 G5：`clock()` 保持單調（G5 加暫停，會動到時鐘） |
| `pts − clock` 一定 ≤ 0，量不到原點錯誤（例如 AAC priming 21～44 ms） | 量法符合 REQ-PLAY-013。實際對齊由使用者或 qa 用眼睛與耳朵確認。elst 與 priming 在 G7 處理 |
| 每條串流記憶體中最多 4 個 fragment | 不處理。PSS 在目標內。G7 換 Netflix 串流時重新量 |
| cpal 一直沒有 callback 時畫面停住 | G6（已在 backlog） |
| 解碼錯誤後沒有 `ResetDecoder` | G6（G6 加 `ResetDecoder`） |

**G4-FONTMEM：** swe-6 完成（ddbec33）。PSS 157 → 127／120 MiB（少 30～37 MiB，條件 25 MiB），`Pss_Anon` 少約 38 MB；兩個 `.ttc` 映射合計 Pss 876 kB。35 個測試通過。review 單 `handoff/G4-FONTMEM-review.md`（nf-review-6，w1A:pS）。

### lead 決定 17：G5 範圍與 REQ-PLAY-060、061 移到 G6

- G3-SYNC 維持 Merged、等人工確認：同意。
- G5 交接單已預寫：`handoff/G5.md`。G4-FONTMEM 合併後派給 swe-7。
- **REQ-PLAY-060、061（切換音軌）移到 G6（v0.2.0）**。技術理由：切換音軌要從目前播放位置開始下載另一條音軌，需要 G6 的 sidx 索引與 HTTP Range 下載。在 G5 做只能從頭下載再丟棄，Netflix 的長片不可行，做了也要在 G6 重寫。Angel One 測試內容一起移到 G6。
- G5 只做 REQ-PLAY-062（Sintel 單一音軌的選單）。REQ-PLAY-070 表中左右方向鍵（跳 10 秒）屬於跳轉，在 G6 驗收。
- 字幕預設語言的「設定值」在 G5 用命令列參數 `--sub-lang`（與環境變數 `NFVIEW_SUB_LANG`）實作，不做設定檔。外部字幕檔參數是 `--subs <檔案>`。
- 給 pm：v0.1.0 的範圍少了 060、061，請更新 backlog 與 next.md。
- 給 sa：REQ-PLAY-060、061 的里程碑改 G6；REQ-PLAY-070 註明左右方向鍵在 G6 驗收；REQ-PLAY-052 的「參數見 G5 交接單」可以改成 `nfview test-play --subs tests/fixtures/subs/zh-Hant.vtt`。

### lead 決定 18：G5 派工

- G4-FONTMEM 合併（68f8682）後，main 2e15adf 建好 `src/ui.rs` 空檔與 `pub mod ui;`，build 通過。
- G5：swe-7，pane w1A:pT，worktree `wt/G5-swe-7`，交接單 `handoff/G5.md`。

### lead 決定 19：G5 送審與偏差判斷

- swe-7 完成（7a44eeb、438f10d）。13 項驗收都有輸出。效能：控制列顯示時 CPU 34.2%、PSS 276 MiB；全螢幕隱藏時 CPU 27.2%、PSS 283 MiB（上限 40%、300 MiB）。review 單 `handoff/G5-review.md`（nf-review-7，w1A:pV）。
- 偏差判斷：
  - 單擊等待 180 ms（交接單寫約 300 ms）：同意。REQ-PLAY-011 要求 200 ms 內，交接單的 300 ms 和需求衝突，是 lead 的錯。
  - 字幕預先下載：同意，只限測試內容。Netflix 一部片有幾十條字幕，G7 改成只預先下載預設語言與最近用過的語言。請 pm 記在 G7 備註。
  - 字幕按鈕固定寬度、控制列只在全螢幕自動隱藏、`NFVIEW_UI_LAYOUT`：同意。
- 已知限制：
  - X11（XWayland）離開全螢幕時視窗下移 28 px（winit 0.30）。預設的原生 Wayland 正常。登錄為 **DEF-X11-FS-POS**，優先度低，目標 0.2.0 以後，請 pm 登錄。
  - 控制列顯示時 CPU 多約 7 個百分點（每張畫面都重畫控制列）。登錄為技術債 **TD-UI-REPAINT**（控制列只在時間文字或輸入改變時重畫，影片用獨立的 paint callback），目標 0.2.0。G7 的 Netflix 量測如果超過 40%，提前處理。

### lead 決定 20：G5 PASS 與 review 建議的處理

- G5 review PASS，已通知 platform 合併。合併後 v0.1.0 的目標功能任務都在 main 上，pm 可以依 next.md 通知 platform 切線。
- review 建議分配：

| 建議 | 處理 |
|---|---|
| 1 開播前暫停時每 5 ms 重畫 | 新任務 G5-FIX |
| 2 字幕下載失敗時按鈕與畫面不一致、`loading` 被 prefetch 誤刪 | G5-FIX |
| 3 `--subs` 讀檔沒有大小上限 | G5-FIX（上限 10 MiB） |
| 5 `boxes()` 64-bit size 加法溢位（moov 來自網路，debug panic、release 可能無限迴圈） | G5-FIX，`mp4::read_box` 一起檢查 |
| 6 開視窗前同步下載 manifest，網路慢時超過 REQ-PLAY-002 的 5 秒 | G5-FIX：字幕清單改到背景取得，先開視窗 |
| 4 `set_clock` 跳轉後時鐘停住 | G6（跳轉時才有呼叫端） |
| 7 長時間暫停後 HTTP 連線可能被關閉 | G6（Range 下載後從目前位置重新連線） |

- **G5-FIX**（請 pm 登錄，目標 v0.1.0）：G5 合併後從 main 建 worktree，派給 swe-8。如果 platform 已經切出 release/v0.1.0，G5-FIX 合併後要 pick 到 release 分支，交接單會寫明。

### lead 決定 21：G5-FIX 派工、改用 agent_tab.py

- G5 已合併（25daf07 測試報告）。G5-FIX 交接單 commit f2b2574，worktree `wt/G5-FIX-swe-8`，用 `tools/agent_tab.py` 開 tab（swe-8，nf-swe-8，w1A:pX）。v0.1.0 等 G5-FIX 合併後切線，不用 pick。
- 之後開 swe 與 review tab 一律用 `tools/agent_tab.py`。review 判定由 hook 自動通知 lead。

### lead 決定 22：GUI 測試一律無頭執行

- 使用者要求：測試視窗不可開在使用者桌面。所有 GUI 執行改用 `tools/headless.sh`。
- 已在 G5-FIX 交接單加補充並通知 swe-8：用 headless.sh；禁止 xdotool、ydotool、`/dev/uinput`、KWin script（都會作用在使用者桌面）；模擬輸入改用程式內的 `NFVIEW_UI_SCRIPT`（G5-FIX 新增，之後 qa 與 G6 沿用）；不截圖，畫面訊息用 log 證明。
- 之後所有交接單的驗收步驟都照這個規則寫。
- 給 coordinator：`tools/headless.sh` 還沒 commit 到 main，worktree 裡沒有這個檔，目前交接單用主 tree 的絕對路徑。建議 commit 並寫進 AGENTS.md 的硬界線。qa 的實測流程也要改（G5 的 qa 驗收原本會用到滑鼠與鍵盤）。

### lead 決定 23：G5-FIX 送審

- swe-8 完成（5e4e9fa），全部驗收用 headless.sh 重跑。開播前暫停 CPU 2.5%；字幕載入失敗會還原選單並顯示提示；11 MiB 字幕檔結束碼 1；45 個測試通過；manifest 延遲 6 秒時 3.61 秒出現畫面；60 秒回歸丟棄 0、p95 2.0 ms。
- 偏差都同意：`order` 向量、`NFVIEW_SUBS_LIST_DELAY_MS`（不用 `tc`，避免 sudo 與影響整台機器）。
- `test_audio.rs` 的 `boxes()` 也沒有檢查溢位：只是測試指令，登錄技術債 **TD-TESTAUDIO-BOXES**，併入 G6 的 TD-FRAGSAMPLE-DUR（那時會刪掉 test_audio 自己的解析）。請 pm 記在 TD-FRAGSAMPLE-DUR 備註。
- `NFVIEW_UI_SCRIPT` 語法寫在 `handoff/G5-FIX.md` Reply，qa 實測 G5／G5-FIX 時用它搭配 headless.sh。
- review 單 `handoff/G5-FIX-review.md`（nf-review-8）。

### lead 決定 24：G5 qa 未測完 3 項的無頭輸入方法

採用選項 2（程式內的測試輸入），不做選項 1（無頭 KWin 加 Xwayland 再用 xdotool）。理由：選項 1 測的是 X11 路徑，不是預設的原生 Wayland；而且 xdotool 只要 `DISPLAY` 設錯就會打到使用者桌面的 `:0`。

選項 2 已經存在：G5-FIX 新增的 `NFVIEW_UI_SCRIPT`（語法見 `handoff/G5-FIX.md` Reply）。G5-FIX 合併後（或用 rc），3 項照下面測：

| 項目 | 方法 | 判定 |
|---|---|---|
| 條件 9：控制列隱藏時的效能 | `NFVIEW_UI_SCRIPT="3.0:key=f" tools/headless.sh ./target/release/nfview test-play 100 --subs tests/fixtures/subs/zh-Hant.vtt`，log 出現 `bar hidden` 後執行 `tools/measure.sh '^\./target/release/nfview test-play' 60` | avg CPU ≤ 40%、avg PSS ≤ 300 MiB |
| 條件 4：原生 Wayland 按 Esc 回到原視窗 | `NFVIEW_UI_SCRIPT="3.0:key=f;5.0:key=escape"`，重複 5 次 F／Esc。看 `[ui] ... fullscreen=... inner=... outer=...` log | Esc 後 `inner` 尺寸和進入前相同。**位置不判定**：Wayland 協定不讓應用程式知道自己的視窗位置，`outer` 的座標不可靠，位置由 compositor 還原。X11 的位置偏移是已知缺陷 DEF-X11-FS-POS |
| 條件 12：關閉視窗 3 次、暫停中關閉 1 次 | `NFVIEW_UI_SCRIPT="5.0:key=q"` 3 次；`NFVIEW_UI_SCRIPT="4.0:key=space;6.0:key=q"` 1 次 | 結束碼 0，`coredumpctl list nfview` 沒有新紀錄 |

- 條件 12 的說明：視窗管理員的關閉要求（xdg_toplevel close）和 `Q`（`ViewportCommand::Close`）在 eframe 內走同一條關閉流程（`on_exit` → `run_native` 回傳 → `engine.finish()`）。無頭環境沒有安全的方法從外部送 WM 關閉要求，所以用 `Q` 代替，視為等效。
- 給 sa：REQ-PLAY-041「回到原視窗大小與位置」在原生 Wayland 只能驗大小。請在驗收條件註明位置只在 X11 驗收（目前 X11 有 DEF-X11-FS-POS）。
- 給 qa：G5-FIX 合併後依上表補測，寫在 `docs/qa/G5.md`。出 rc 後再用 `nfview-rc` 重測時沿用同一方法。

### lead 決定 25：名額用滿（0.2.0／0.3.0 先開發）

- G5-FIX review PASS，已合併（a5384f8）。
- G6 拆成兩段：**G6-INDEX**（sidx 索引、Range 下載、TD-FRAGSAMPLE-DUR、TD-TESTAUDIO-BOXES、G5-FIX review 建議 5～6 的 mp4 邊界檢查；不碰 engine 與 ui）與 **G6-SEEK**（engine 與 ui 的跳轉、切換音軌、Angel One，依賴 G6-INDEX）。
- 已派工（基底都是 a5384f8 之後的 main，review PASS 後等 v0.1.0 切線才合併）：

| 任務 | swe | pane | 檔案範圍 |
|---|---|---|---|
| B0 | swe-11 | w1A:p0 | `docs/catalog/api.md`（只讀原始碼，不送請求到 Netflix） |
| G6-INDEX | swe-9 | w1A:p13 | `src/seek_index.rs`（新）、`src/mp4.rs`、`test_audio.rs`、`test_index.rs`（新） |
| TD-UI-REPAINT | swe-10 | w1A:p14 | `src/ui.rs`、`src/video_out.rs`；含 G5-FIX review 建議 1～3 |

- 三個任務的檔案範圍不重疊。`src/seek_index.rs` 與 `test-index` 的空檔已在 main 建好（4283323）。
- 下一步：G6-INDEX 合併後派 G6-SEEK。DEF-X11-FS-POS 優先度低，名額空出時再派。
- 需要使用者的事集中在 `handoff/USER-REQUESTS.md`（人工確認 4 項、G7 帳號準備 3 項）。

### lead 意見 26：v0.2.0 計畫

- 同意目標、排除與派工順序。
- backlog 的 `G6` 那一列已經拆成 G6-INDEX 與 G6-SEEK，請把 `G6` 列標成「已拆分」或刪除，避免切線檢查時被當成未完成的任務。
- G7 的開發限制：swe 不能播 Netflix，只有 qa 可以。G7 交接單會這樣分工：swe 用 Sintel 實作「license 與串流來源可替換」的介面（engine 不再直接呼叫 `testcontent::license`），並用假的 MSL 回應寫單元測試；qa 用真實帳號跑驗收。G6-SEEK 派工時，lead 再決定 G7 是否拆出不碰 engine 的一段先做。
- 目前 3 個名額用滿（B0、G6-INDEX、TD-UI-REPAINT），沒有新的派工。

### lead 決定 27：聲音送 nfnull 後的驗收方法（回覆 sa 提問）

**做法：程式內統計，印到 log。不用 `parec` 錄 nfnull.monitor。**

- 理由：錄 monitor 等於把解密後的音訊經 PipeWire 送給另一個程序。這違反硬界線「解密後的音訊只留在本程序記憶體中，不經管線送到其他程序」。換成 Netflix 內容後更不能這樣做。
- 程式內統計只輸出彙總數字（RMS、增益），不輸出樣本，不寫檔。

**規格（新任務 TD-AUDIO-STATS，改 `src/audio.rs`，必要時改 `src/engine.rs` 印 log 的位置）：**

1. 環境變數 `NFVIEW_AUDIO_STATS=1` 時才啟用。沒設時行為和 log 都不變。
2. cpal callback 只做累加：音量前與音量後的平方和、frame 數。用原子變數或無鎖結構。callback 內不印 log、不配置記憶體、不加鎖等待。
3. 另一個執行緒每秒讀出並歸零，印一行：
   `[audio] stats t=<時鐘秒數> frames=<n> rms_src=<dBFS> rms_out=<dBFS> gain=<0.00~1.00> muted=<0|1> track=<語言或 ->`
   - dBFS 取小數 1 位。沒有樣本或全為 0 時印 `-inf`。
   - `gain` 是實際乘上去的倍率（含靜音時的 0）。
   - `track`：本任務先印 `-`。G6-SEEK 實作切換音軌時，改成實際播出的 PCM 所屬的音軌語言（在解碼時標記，不是選單的選擇）。
4. 第一次出現 `rms_out > -60 dBFS` 時印一行：`[audio] first sound t=<從程式啟動起算的秒數>`。
5. 單元測試：已知振幅的正弦波，RMS 誤差 < 0.1 dB；全 0 印 `-inf`。

**替代驗收（sa 依此改 REQ 的驗收條件）：** qa 設 `NFVIEW_AUDIO_STATS=1`，用主 tree 的 `tools/headless.sh` 執行，讀 log。

| REQ | 替代量法 |
|---|---|
| REQ-PLAY-002 | `first sound t=` ≤ 5.0 |
| REQ-PLAY-010 | 暫停期間的每一行 `frames=0` 或 `rms_out` ≤ -90 dBFS |
| REQ-PLAY-023 | 暫停中跳轉後，到恢復播放前的每一行同 010 |
| REQ-PLAY-030 | 0%：`rms_out` ≤ -90 dBFS。100%：`gain=1.00`。50%：`gain` 介於 0 與 1 之間（不含兩端）。每一行 `rms_out − rms_src` 和 `20·log10(gain)` 相差 ≤ 0.5 dB（有限值時） |
| REQ-PLAY-032 | 第 1 次 `M` 後：`muted=1` 且 `rms_out` ≤ -90 dBFS。第 2 次 `M` 後：`muted=0`、`gain=0.70`（±0.01），且 `rms_out − rms_src` 條件同 030 |
| REQ-PLAY-060 | 選某音軌後 2 秒內，`track=` 變成該語言，且 `rms_src` > -60 dBFS |

- 這些量法驗證「送到裝置的訊號」。音質與嘴型等主觀項目，每個正式版仍由使用者用 `nfview-rc` 人工確認一次（`handoff/USER-REQUESTS.md` A 節）。
- 排程：TD-AUDIO-STATS 目標 0.2.0，下一個空出的 swe 名額就派。G6-SEEK 也會改 `src/audio.rs`，所以 TD-AUDIO-STATS 要在 G6-SEEK 派工前合併。REQ-PLAY-023、060 在 G6-SEEK 驗收時用這個量法。
- v0.1.0：002、010、030、032 已有 qa 的 log 驗收加使用者人工確認（rc.1），不重測。

### lead 紀錄（2026-12-14）

- B0 第 2 輪（b800ac7）已送 nf-review-9（w1A:p16）再審。
- G6-INDEX 完成（138f8cf），review 開在 nf-review-10（w1A:p17）。
- TD-AUDIO-STATS 派給 swe-12（w1A:p18，worktree `wt/TD-AUDIO-STATS-swe-12`，基底 95e27c8），Scope 只有 `src/audio.rs`。
- swe 名額：swe-10 TD-UI-REPAINT、swe-12 TD-AUDIO-STATS 在做；swe-9、swe-11 等 review。review FAIL 時由原 swe 修正。

### lead 決定 28：G6-INDEX review PASS

- G6-INDEX（138f8cf）review PASS，通知 platform 合併。G6-INDEX 是 v0.2.0 目標任務，v0.1.0 已切線，可以現在合併。
- review 建議 1～5 併入 G6-SEEK 的交接單：
  - 建議 1：`fragment_samples` 改成檢查樣本總數（`out.len() + count > buf.len()` 時回傳錯誤）。
  - 建議 2：`dts += dur` 改用 `checked_add`。
  - 建議 3：trun 與 tfhd 都沒有 duration 時，改用 `trex` 的 `default_sample_duration`。
  - 建議 4：`locate` 寫明索引不可為空，或改回傳 `Option<usize>`。
  - 建議 5：`Fragment.start` 是呈現時間。跳轉後丟棄畫面時用 pts（`dts + cto`）比較。
- 建議 6 寫進 G7 交接單（`load(Some)` 4 MiB 上限）。建議 7 不處理（只影響測試指令）。
- B0 第 2 輪 FAIL（`StaleRow` 無限迴圈），退回 swe-11 做第 3 輪。
- 之後開 review tab 一律用主 tree 當 cwd，hook 才會生效。

### lead 決定 29：B0 PASS、派 G7-NET

- B0 第 3 輪（fb4fd8a）review PASS。B0 是 v0.3.0，列在 v0.2.0 的排除清單，**等 v0.2.0 切線後**由 platform 合併。第 3 輪的 4 項建議（`continue_watching` 的 `RowId`、規則 6 的寫法、同時 `StaleRow`、多排比對）放進 B1 交接單。
- G7 拆出 **G7-NET**（v0.2.0），派給 swe-13（w1A:p1A，worktree `wt/G7-NET-swe-13`，基底 958706d，含 G6-INDEX）：
  - 新模組 `src/nfsource.rs`：manifest 解析成全部音軌、字幕、sidx 位置。
  - `msl.rs`：HTTP 逾時。
  - `negotiate`：另外回傳 xid。
  - `player.rs`：Ctrl-C handler 提早安裝（DEF-CTRLC-UAF review 建議 2）。
  - 不碰 engine、ui、audio，和 TD-UI-REPAINT、TD-AUDIO-STATS 的檔案範圍不重疊。
  - swe 不送請求到 Netflix。合併後由 qa 經租約驗收。
- G7 本體（engine 接 Netflix）等 G6-SEEK 與 G7-NET 合併後再派。
- B1 改 `msl.rs` 的 `Site`／`Cookies`，和 G7-NET 改同一個檔。B1 等 G7-NET 合併後再派。

### lead 決定 30：TD-AUDIO-STATS PASS、修正決定 27 的判定表、拆 G6-UI

- TD-AUDIO-STATS（36c265a）review PASS，通知 platform 合併（v0.2.0 目標任務）。
- **決定 27 的替代驗收表以本節為準**（依實作與 review 建議 1～3 修正）：
  - stats 行沒有 `muted=` 欄位。靜音狀態看 `[ui] ... muted=true` 那一行。
  - 判定規則：音量、靜音、暫停、播放、跳轉、切換音軌等事件之後的**第一行 stats 是混合值，略過不判**。下表的「每一行」都是指事件後第二行起。
  - REQ-PLAY-002：`[audio] first sound unix=` 減去啟動前記下的 `date +%s.%3N` ≤ 5.0。`unix` 是該秒視窗結束的時間，比實際出聲晚 0～1 秒，判定偏嚴，不會誤判 PASS。
  - REQ-PLAY-010、023：暫停後（略過第一行）每一行 `frames=0` 或 `rms_out` ≤ -90 dBFS。
  - REQ-PLAY-030：0% 時 `gain=0.00`、`rms_out=-inf`；100% 時 `gain=1.00`；50% 時 `gain=0.50`，且 `rms_out − rms_src` 和 `20·log10(gain)` 相差 ≤ 0.5 dB。
  - REQ-PLAY-032：`[ui]` 行 `muted=true` 之後，`gain=0.00` 且 `rms_out=-inf`；`muted=false` 之後 `gain=0.70`，`rms_out − rms_src` 條件同 030。
  - REQ-PLAY-060：不變（`track=` 由 G6-SEEK 實作）。
  - `NFVIEW_UI_SCRIPT` 的方向鍵名稱是 `up`、`down`、`left`、`right`（G5-FIX.md 已更正）。
- **REQ-PLAY-081 的驗收不可用 `nmcli networking off`**：會切斷使用者本機的網路，也影響其他 agent。改用測試用環境變數 `NFVIEW_INJECT_NET_ERR=<開始秒數>:<持續秒數>`（G6-SEEK 實作），這段時間內下載請求直接失敗。請 sa 改驗收條件。
- G6-SEEK 拆成兩段：
  - **G6-SEEK**：只做 engine 的部分，用新指令 `test-seek`（不開視窗）驗收，派給 swe-14。
  - **G6-UI**：進度條拖動、左右方向鍵、音軌選單、網路錯誤訊息。要改 `ui.rs`，和 TD-UI-REPAINT 衝突，等 TD-UI-REPAINT 與 G6-SEEK 都合併後再派。REQ-PLAY-020～023、060、070 的「用 UI 操作」部分在 G6-UI 驗收。

### lead 決定 31：網路注入涵蓋所有對外請求（回覆 sa 提問）

- `NFVIEW_INJECT_NET_ERR` 擴大成涵蓋**所有對外 HTTP 請求**。格式：`<開始秒數>:<持續秒數>[:<範圍>]`。
  - 秒數從程序啟動起算。
  - 範圍：`all`（預設）、`media`（影音與字幕下載）、`msl`（handshake、manifest、license、release、events）、`catalog`（shakti、`/browse`）。可用逗號列多個，例如 `msl,catalog`。
  - 注入期間，該範圍的請求不送出，直接回傳錯誤 `injected network error (<範圍>)`。log 和真的網路錯誤走同一條路徑。
- 實作：共用模組 `src/netinject.rs`（lead 建空檔）。G6-SEEK 實作模組本體，並接到影音下載（`media`）。之後的任務各自接自己的請求：
  - G7：`msl`（REQ-PLAY-092 用 `:msl`，只讓 release 失敗，不影響已在記憶體的串流）。
  - B1／B3：`catalog`（REQ-BRW-004）。
  - B4：`msl` 的 events（REQ-BRW-052）。
- sa 依此改 REQ-PLAY-092、REQ-BRW-004、REQ-BRW-052。`20:30` 可以：重試間隔 1＋2＋4＝7 秒，加上每次請求逾時，都在 30 秒內。
- 這個環境變數只供測試。沒設時沒有任何影響。

### lead 決定 32：TD-UI-REPAINT 量測結論、G6-SEEK 派工

- TD-UI-REPAINT（abf0eed）：接受「不改繪製方式」。swe-10 用每個執行緒的 CPU 與執行緒 CPU 計時量出控制列只占約 0.3 個百分點；G5 的 7 個百分點差距是 `cdm` 執行緒（約 90% 的 CPU）隨機器負載的雜訊。要降低 CPU 應看 CDM 解碼，這是 Widevine 內部，播放器端可做的有限，先不開任務；G7 的 Netflix 量測超過 40% 時再評估。
- 接受 `key=arrowdown` 別名（`script_key`），舊交接單的寫法也能用。
- review 開在 nf-review-13（w1A:p1D，cwd 主 tree）。
- swe-10 回報 PipeWire stream-restore 可能把使用者的 nfview-rc 記到 nfnull，已上報 coordinator。
- G6-SEEK 用 issue #3 派給 swe-14（w1A:p1C，worktree `wt/G6-SEEK-swe-14`，基底 1f28ea8，含 TD-AUDIO-STATS 與 `netinject` 空檔）。
- swe 名額：swe-13 G7-NET、swe-14 G6-SEEK 在做；swe-10 等 review。TD-UI-REPAINT 合併後派 DEF-X11-FS-POS（改用 issue）；G6-UI 等 G6-SEEK 合併。

### lead 紀錄（2026-12-14）

- TD-UI-REPAINT review PASS，已通知 platform 合併。review 建議 1～3（測試沒測到重畫順序、多餘的 `let _ = &tx;`、註解）不處理，留給下次改 `ui.rs` 的任務順手修。
- DEF-X11-FS-POS 用 issue #4 派給 swe-15（w1A:p1E），基底是 TD-UI-REPAINT 分支（abf0eed），只改 `src/ui.rs`。X11 驗證需要 headless.sh 的 X11 模式，已請 coordinator 加入；加入前 swe 先做根因與實作。
- swe 名額 3/3：swe-13 G7-NET、swe-14 G6-SEEK（issue #3）、swe-15 DEF-X11-FS-POS（issue #4）。

### lead 決定 33：G7-NET PASS、review 建議分配、B0 Q1 交給使用者

- G7-NET（3e201bd）review PASS，通知 platform 合併。合併後由 qa 經租約驗收（交接單「qa 驗收」3 項）。
- review 建議分配到 **G7 本體**的交接單：
  - 建議 1：在 `Msl::handshake` 前與 `spawn_cdm` 前各檢查一次 `player::interrupted()`。已中斷就不取 license，結束碼 130。
  - 建議 2：license 前按 Ctrl-C 的提示文字不要寫「finishing license release」。
  - 建議 4：`from_manifest` 對沒選到的音軌、字幕軌，欄位有問題時略過並記錄欄位位置，不讓整部片失敗（真實 manifest 較脆弱）。
  - 建議 5（既有問題，E123 風險）：第 1 次 license 成功但沒有可用 key 時，改用 title PSSH 重試前，要先 release 第 1 次的 license。
  - 建議 3 只是文件差異，不處理。
- B0 的 Q1（網頁版首頁是否仍用 `pathEvaluator`）要在使用者自己的 Chrome 開 DevTools 看，qa 做不到。寫進 `handoff/USER-REQUESTS.md` D 節，請 coordinator 轉給使用者。B1 不等 Q1，照 B0 的設計先做；Q1 結果是「不用」時，lead 再調整 B1。
- B1（v0.3.0）在 G7-NET 合併後用 issue 派工（兩者都改 `msl.rs`）。

### lead 紀錄（2026-12-14）

- B1（v0.3.0）用 issue #5 派給 swe-16（w1A:p1H，worktree `wt/B1-swe-16`，基底 c82ffed，含 G7-NET 與 `catalog` 空檔）。第一次開 tab 時 `agent start` 回 `agent_pane_busy`，已關掉那個 tab 重開。
- swe 名額 3/3：swe-14 G6-SEEK（#3）、swe-15 DEF-X11-FS-POS（#4）、swe-16 B1（#5）。

### lead 決定 34：補滿名額（TD-X11-FS-RAPID、G7-NET2）

- TD-X11-FS-RAPID（issue #8）移除 hold，派給 swe-17（w1A:p1P），基底 a471b3d。
- 從 G7 本體拆出 **G7-NET2**（issue #9，v0.2.0，G7 的一部分），派給 swe-18（w1A:p1Q）：G7-NET review 建議 1、2、4、5（license 前的 Ctrl-C 檢查、提示文字、manifest 容錯、第 1 次 license 沒有可用 key 時先 release）。只改 `netflix.rs`、`player.rs`、`nfsource.rs`，和 G6-SEEK 不重疊。G7 本體交接單不再包含這 4 項。
- netinject 接 catalog 的小單不能現在開：`netinject.rs` 的實作在 G6-SEEK 的 worktree（尚未 commit），G6-SEEK 合併前開會衝突。G6-SEEK 合併後再開。
- swe 名額 3/3：swe-14 G6-SEEK（#3）、swe-17 TD-X11-FS-RAPID（#8）、swe-18 G7-NET2（#9）。

### lead 決定 35：G6-SEEK 跳轉延遲受網路限制

- G6-SEEK（PR #12）實測 `resume_ms` 多數 1.0～2.8 s。瓶頸是網路：本機到 GCS 約 1.5 MB/s，每個 Range 請求的 TTFB 0.2～1.0 s；Sintel 每 4 s 一個關鍵畫格，fragment 2～6 MB。engine 端從拿到位元組到出第一張畫面約 30 ms。目標在 fragment 開頭時 0.6～1.0 s。
- lead 接受，不列為 FAIL。
- **給 sa：** REQ-PLAY-020、021、023 的「1 秒內」依賴網路與內容的 GOP，qa 無法穩定判定。請改成：
  1. 目標在 fragment 開頭時 `resume_ms` ≤ 1000；
  2. 其他目標 `resume_ms` ≤ 「該 fragment 開頭到目標的下載時間 + 1000 ms」，或改用固定上限 3000 ms（由 sa 與 pm 決定）；
  3. 每次記錄 `resume_ms`。
- 新技術債 **TD-AUDIO-SWITCH-GAP**：切換音軌時，新音軌下載完成前時鐘與畫面停住 315～1494 ms。改成新音軌就緒前繼續播舊 PCM。目標版本由 pm 決定。

### lead 決定 36：G7-NET2 PASS、開 G7-NET3

- G7-NET2（PR #11）review PASS，已通知 platform 合併。觀察 1、2 接受目前行為。
- 新任務 **G7-NET3**（issue #13，建議 v0.2.0），派給 swe-19（w1A:p1V），基底 G7-NET2 分支：license 取得後的所有錯誤路徑都要 release。包括 review 觀察 3（`update` 失敗）、第 2 次 license 沒有可用 key，以及 `negotiate` 成功後、播放開始前的錯誤。用 guard 確保 release 正好 1 次。
- pm 已決定：跳轉時間固定上限 3000 ms；TD-AUDIO-SWITCH-GAP 目標 0.3.0。

### lead 決定 37：G6-SEEK 合併後派 G6-UI 與 G6-SEEK-FIX

- G6-SEEK（PR #12）review PASS，platform 已合併（4b5af3d）。
- **G6-UI**（issue #14，v0.2.0）派給 swe-20（w1A:p1X），基底 4b5af3d。
  - 工作：把 engine 的跳轉、音軌、片尾、網路中斷接到 `ui.rs`。
  - 需求：REQ-PLAY-014、020～024、060、061、070、081、082。
  - Scope：`ui.rs`、`test_play.rs`。
  - 新增 `NFVIEW_UI_SCRIPT` 動作 `seek=<秒>`、`track=<語言>`，以及 `[ui] ... seek` log，給 qa 判定。
  - 包含 TD-UI-REPAINT review 建議 1、2。
- **G6-SEEK-FIX**（issue #15，v0.2.0）派給 swe-21（w1A:p1Y），基底 4b5af3d。
  - 工作：G6-SEEK review 建議 1～7。
  - Scope：`engine.rs`、`audio.rs`、`testcontent.rs`、`test_seek.rs`。
  - 建議 5（`test-play <秒數>` 改用實際播放時間）在 engine 內，所以改由本任務處理，不交給 G6-UI。這一點更正 issue #3 的分配留言。
- 兩個任務的檔案不重疊。G7 本體在 G6-SEEK-FIX 與 G7-NET3 合併後才派。
- swe 名額 3/3：swe-19 G7-NET3（#13）、swe-20 G6-UI（#14）、swe-21 G6-SEEK-FIX（#15）。

### lead 決定 38：G7-NET3 合併、B2 派工

- G7-NET3（PR #16）review PASS，platform 已合併（98094d9）。review 建議 N1（`spawn_cdm` 閉包內多餘的 `set_license_held(true)`）併入 G7 本體。
- qa 的 Netflix 申請：G7-NET3 驗收和 G7-NET2 第 2 步是同一次播放，併入同一租約，共 6 次。lead 同意。使用者回覆 E123 前不 grant。
- swe-19 的名額空出，改派下一版的 **B2**（issue #17，v0.3.0），給 swe-22（w1A:p21）。
  - 基底：B1 分支 ddd6348，加 lead 空檔 commit fcf5b82。
  - Scope：`src/poster.rs`、`commands/test_poster.rs`、`Cargo.toml`（只加 `image`，只開 jpeg、png）。
  - 快取鍵：video id 加尺寸。磁碟快取 200 MiB，依最後使用時間淘汰，有效期限 7 天。記憶體快取 64 MiB。
  - 下載：4 個執行緒，後進先出，不帶 cookie。
  - 開發只用本機產生的圖片，不向 Netflix 送請求。
  - REQ-BRW-040、060 在 B3 有畫面後一起驗收。
  - B2 在 v0.2.0 切線且 B1 合併後才合併。
- swe 名額 3/3：swe-20 G6-UI（#14）、swe-21 G6-SEEK-FIX（#15）、swe-22 B2（#17）。

### lead 決定 39：暫停中跳轉的畫面時間 `frame_ms`

- pm 問題：G6-SEEK 的 qa 條件 5（REQ-PLAY-023）無法判定。原因是 `resume_ms` 包含暫停的時間。
- 決定：在 G6-SEEK-FIX（#15）加第 8 項。
  - engine 的 `EventReport` 加 `frame_ms`，意思是從 `seek()` 到交出第一張目標位置畫面的時間，播放中與暫停中都記錄。
  - `test-seek` 的 `[seek]` 行在 `resume_ms=` 前印 `frame_ms=`。暫停中交出畫面後就印出。
- REQ-PLAY-023 的「畫面更新成目標位置」改用 `frame_ms` 判定，上限和 `resume_ms` 相同。請 sa 確認 REQ-PLAY-023 的文字是否要改。
- G6-UI（#14）的 `[ui] ... seek done` 行加 `frame_ms`。G6-SEEK-FIX 合併前印 `-`。
- 已通知 swe-20、swe-21，並在 issue #3 告知 qa 條件 5 等 G6-SEEK-FIX 合併後再測。

### lead 決定 40：G6-UI 合併、B2 PASS、B3 派工

- G6-UI（PR #19）review PASS，platform 已合併（3a96d15）。
  - review 建議 2、3、4 在 G6-SEEK-FIX 合併後開 **G6-UI-FIX** 處理，內容：`kick` 判斷、`NFVIEW_NO_AUDIO` 的音軌 log、`frame_ms` 接線。
  - 建議 1、5 是給 qa 的 log 格式注意事項，已寫在 issue #14。
- B2（PR #18）第 2 輪 review PASS。v0.2.0 切線後，platform 先合併 B1（PR #7），再合併 B2。
- **B3**（issue #20，v0.3.0）派給 swe-23（w1A:p25）。
  - 基底：B2 分支 ec2a6fe，加 lead 空檔 commit 34800a8。
  - Scope：`src/browse.rs`、`commands/browse.rs`、`tests/fixtures/browse/`。用自己的 eframe 視窗，不改 `ui.rs`。
  - 資料來源抽成 trait `Source`，有 `Catalog` 與 `FakeSource` 兩種實作。swe 只用假資料開發，真實資料由 qa 驗收。
  - 從瀏覽進入播放（REQ-BRW-022、062）要等 G7 本體，拆成之後的 **B3-PLAY**。
  - 搜尋的 log 不印搜尋文字。
- swe 名額 3/3：swe-21 G6-SEEK-FIX（#15）、swe-22 B2（#17，等切線）、swe-23 B3（#20）。swe-22 已完成，所以實際在開發的只有 2 個。

### lead 決定 41：qa 租約 1 次、G7-PLAY 派工

- coordinator 轉達使用者要求：確認 license 能不能取得。
  - 10:31 lead 用 probe 確認登入有效。
  - lead 執行 `nflease.py grant G7-NET2 qa`，只核准 1 次播放（81205851，播約 10 s 後按 q，確認 `license released`）。
  - 成功時，其他驗收等使用者答覆。E123 時 revoke。見 `handoff/NETFLIX-SESSION.md`。
- coordinator 巡查要求補派。G7 本體拆成 2 段：
  - **G7-PLAY**（issue #21，v0.2.0）派給 swe-24（w1A:p26），基底 main 2117671。
    - 範圍：engine 改成通用內容來源加 license 提供者，新增 nfview 的 `play` 指令，結束時 release 正好 1 次，license 加逾時。
    - 一起處理：G7-NET3 建議 N1、G6-INDEX 建議 6。
  - **G7 第 2 段**之後再派：elst 與 AAC priming、字幕預先下載的限制、Netflix 效能量測、Q-VTT-TSMAP。
- 和 G6-SEEK-FIX 改到相同的檔，分 2 階段處理：
  - 第 1 階段：G7-PLAY 不改 `engine.rs`、`audio.rs`、`testcontent.rs`、`test_seek.rs`。
  - 第 2 階段：G6-SEEK-FIX 合併後，lead 通知 swe-24 執行 `git merge main`，再改 engine。
- backlog 的 TD-FRAGSAMPLE-DUR 已由 G6-INDEX 完成，main 的 `mp4::FragSample` 已有 `dur`。請 pm 更新狀態。
- 名額 3/3，實際在做：swe-21 G6-SEEK-FIX、swe-23 B3、swe-24 G7-PLAY。

### lead 決定 42：G6-SEEK-FIX 合併、G6-UI-FIX 派工

- G6-SEEK-FIX（PR #22）review PASS，platform 已合併（4426e6d）。
  - swe 的 2 個解讀都接受：立刻重連不計入 3 次；暫停 60 s 的驗收改由單元測試驗證。
  - review 建議 1～4 接受目前行為。建議 2（`play_add`）在 G7-PLAY 第 2 階段順手修。
- G7-PLAY（#21）已通知進入第 2 階段（`git merge main`）。
- **G6-UI-FIX**（issue #23，v0.2.0）派給 swe-25（w1A:p28），基底 main 434991b。
  - 工作：`frame_ms` 接線、`kick` 判斷、`NFVIEW_NO_AUDIO` 的音軌 log。
  - Scope：只改 `ui.rs`，不動字幕清單的程式碼（G7-PLAY 可能改那部分）。
- 已通知 qa 用 `frame_ms` 重測 G6-SEEK 條件 5。
- 名額 3/3：swe-23 B3（#20）、swe-24 G7-PLAY（#21）、swe-25 G6-UI-FIX（#23）。

### lead 決定 43：G6-UI-FIX PASS、B-INJECT 派工、MSL 注入補進 G7-PLAY

- G6-UI-FIX（PR #24）review PASS，沒有建議，已通知 platform 合併（v0.2.0）。review 與 swe-25 的 tab 已用 `agent_close.py` 關閉。
- 新任務 **B-INJECT**（issue #25，v0.3.0），派給 swe-26（w1A:p2A）。
  - 基底：B2 分支 ec2a6fe。swe 先執行 `git merge main` 接上 netinject。
  - 工作：`catalog::inject_check()` 改成呼叫 `netinject::check(Scope::Catalog)`。`commands/catalog.rs` 與 `test_poster.rs` 呼叫 `netinject::init()`。
  - 合併順序：B1 → B2 → B-INJECT，都在 v0.2.0 切線後。
  - B3 的 `browse.rs` 也要呼叫 `netinject::init()`。B3 的基底沒有 netinject 的實作，等 B-INJECT 合併後，由 B3 合併 main 時補上，或在 B3-PLAY 補上。
- 決定 31 的遺漏：`msl.rs` 沒有接 `Scope::Msl`。REQ-PLAY-092 需要它，已補進 G7-PLAY（#21）。
- 名額 3/3：swe-23 B3（#20）、swe-24 G7-PLAY（#21）、swe-26 B-INJECT（#25）。

### lead 決定 44：B-INJECT PASS、G7-PLAY FAIL、G7-SUBS 派工

- G7-PLAY（PR #26）review FAIL。
  - 必修 F1：Netflix 串流網址（含簽章 token）會經錯誤訊息寫進 log。
  - 一起做 S2：關窗時印等待 license 請求結束的提示。
  - 取捨 1（manifest 取 2 次）接受，由 qa 實測確認。失敗時，G7 第 2 段改成只取 1 次。
  - 取捨 3（E123 不做重試按鈕）：pm 決定拆出 G7-RETRY（0.3.0，REQ-PLAY-085）。
- B-INJECT（PR #27）review PASS。platform 在 v0.2.0 切線後依序合併 B1 → B2 → B-INJECT。merge 01526fb 已解決 `netflix.rs` 的衝突（`msl::shared(site)`），B1 合併時可以照這個解法處理。
- B3（PR #28）review 中（nf-review-pr28）。
- **G7-SUBS**（issue #29，v0.2.0）派給 swe-27（w1A:p2E），基底 main e5aa2e7。
  - 工作：決定 19 的字幕預先下載限制。只預先下載 forced、預設語言、預設語言在選單上的前後各 1 條；cache 上限 8 條。
  - Scope：`ui.rs` 的字幕部分。
- G7 第 2 段剩下 elst／AAC priming 與 Netflix 效能量測，要改 engine 與 audio，等 G7-PLAY 合併後派。
- 名額：swe-24 G7-PLAY 修正中、swe-27 G7-SUBS 開發中、swe-23 B3 等 review。

### lead 決定 45：G7-PLAY 合併、B3 PASS、G7-AV 與 B3-PLAY 派工

- G7-PLAY（PR #26）第 3 輪 review PASS，platform 已合併（cd751bc，測試報告 6b1a49e）。
  - qa 用真實 Netflix 驗收，每次播放都向 lead 申請租約。
  - 要確認 2 件事：manifest 取 2 次的做法可以播放；log 沒有帶 query 的網址。
- B3（PR #28）第 2 輪 review PASS。
  - 合併順序：v0.2.0 切線後，依序合併 B1 → B2 → B-INJECT → B3。
  - review 建議 N6、N7 併入 B3-PLAY。
- G7-SUBS（PR #30）第 1 輪 FAIL（缺載入中提示）。swe-27 已修正，第 2 輪 review 中（nf-review-pr30b）。
- **G7-AV**（issue #31，v0.2.0，G7 第 2 段）派給 swe-28（w1A:p2M），基底 main cd751bc。
  - 工作：解析 `elst`，對齊影片與音訊的時間原點（含 AAC priming）。
  - 不播出 priming 樣本。
  - REQ-PLAY-101 的 Netflix 效能量測由 qa 執行。
  - Scope：`mp4.rs`、`engine.rs`、`audio.rs`、`seek_index.rs`。
- **B3-PLAY**（issue #32，v0.3.0）派給 swe-29（w1A:p2N），基底 B3 分支 ac3a9e8，先執行 `git merge main`。
  - 工作：同一個視窗內完成「瀏覽 → 播放 → 回到詳細頁」。
    - `ui.rs` 的 Player 改成可以嵌入，`ui::run` 的行為不變。
    - 開啟片名的步驟抽成 `netflix::open_title`。
    - 回到詳細頁前先 `finish`，在這一步 release license。
    - `--fake` 時播 Sintel。
  - `ui.rs` 等 G7-SUBS 合併後才改。
  - 一起處理：B3 review N6、N7，以及 browse 呼叫 `netinject::init()`。
- G7-RETRY（REQ-PLAY-085）等 B3-PLAY 做出嵌入的 Player 後再派。
- TD-AUDIO-SWITCH-GAP 要改 engine 與 audio，等 G7-AV 合併後再派。
- 名額 3/3：swe-27 G7-SUBS、swe-28 G7-AV、swe-29 B3-PLAY。

### lead 紀錄（2026-12-14）：G7-SUBS PASS、G7-SUBS-FIX 派工

- G7-SUBS（PR #30）第 2 輪 review PASS，已通知 platform 合併（v0.2.0）。
- review 的 N1～N4 開 **G7-SUBS-FIX**（issue #33，v0.2.0），派給 swe-30（w1A:p2Q），基底 G7-SUBS 分支 17d34b7。N2 最重要：使用者選取的字幕在預先下載中失敗時，沒有提示，也沒有恢復前一條。
- G7-SUBS-FIX 只改 `ui.rs` 的字幕下載與提示部分。B3-PLAY 只改 `ui.rs` 的 App 結構。兩者已互相提醒。
- Netflix 申請：G7-PLAY 的 8 次，加上原 G7 的驗收項目，總計最多 10 次 license，等使用者答覆。
- 名額 3/3：swe-28 G7-AV（#31）、swe-29 B3-PLAY（#32）、swe-30 G7-SUBS-FIX（#33）。

### lead 紀錄（2026-12-14）：G7-AV PASS、TD-AUDIO-SWITCH-GAP 派工

- G7-AV（PR #34）review PASS，已通知 platform 合併（v0.2.0）。4 個 nit 都接受目前行為。REQ-PLAY-101 的 Netflix 效能量測併入 G7-PLAY 租約的其中 1 次。
- **TD-AUDIO-SWITCH-GAP**（issue #36，v0.3.0）派給 swe-31（w1A:p2T），基底 G7-AV 分支 c60d188。
  - 工作：切換音軌時，新音軌就緒前繼續播舊 PCM，在新音軌第一個樣本的時間點接上，時鐘連續。
  - `EventReport` 加 `gap_ms`。
  - Scope：`engine.rs`、`audio.rs`、`test_seek.rs`。
- 名額 3/3：swe-29 B3-PLAY（#32）、swe-30 G7-SUBS-FIX（#33，review 中）、swe-31 TD-AUDIO-SWITCH-GAP（#36）。
- B4（issue #37，v0.3.0）派給 swe-32（w1A:p2V），基底 B-INJECT 分支 e478516，加上 lead 空檔 commit 6778dd6。只做 `events.rs` 的協定與狀態機模組，以及 `msl.rs` 的 event 請求函式。接到播放路徑的部分拆成 B4-WIRE，等 B3-PLAY 與 TD-AUDIO-SWITCH-GAP 合併後再派。
- G7-SUBS-FIX（PR #35）review PASS，已交給 platform。
- 名額 3/3：swe-29 B3-PLAY（#32）、swe-31 TD-AUDIO-SWITCH-GAP（#36）、swe-32 B4（#37）。

### lead 決定 46：`release.py` 只看 first-parent

- 問題（pm、`docs/releases/next.md`「切線注意」）：
  - `tools/release.py` 的 `tasks_in` 用 `git log` 掃描範圍內的所有 commit。
  - swe 在分支內執行 `git merge main` 產生的 `Merge branch 'main' into G7-PLAY`（5d0ee6e、3196089）也符合 `TASK` 的格式，所以 `main` 被列成任務，promote 會卡住。
  - B-INJECT（01526fb）、B3-PLAY、G7-SUBS-FIX 之後也會遇到同樣的問題。
- 根因：任務的合併 commit 一定在 main 的 first-parent 鏈上。release 分支上的 cherry-pick 與 revert 也在 first-parent 鏈上。分支內部的 merge 不在這條鏈上，但 `tasks_in` 沒有限制。`task_merges` 已經用了 `--first-parent`，`tasks_in` 沒有。
- 決定：
  - `tasks_in` 的 `git log` 加 `--first-parent`，只改這 1 處。
  - 不要把 `main` 加進排除清單：cut 會 revert 那 2 個 commit。
  - 由 platform 在切線前修改，commit 說明寫 `release: tasks_in follows first-parent only (lead decision 46)`。
- 驗證（platform）：
  - 修改後執行 `release.py status`，任務清單沒有 `main`，其他任務和修改前相同。
  - 在 release 分支上，cherry-pick 的任務仍然列出。
- v0.1.0 的 11 項出現在 v0.2.0 的清單裡：v0.1.0 還沒出正式版，這是工具的預期行為，不在本決定範圍內。

### lead 紀錄（2026-12-14）：B1 衝突、B4 FAIL

- B1（PR #7）和 main 在 `src/netflix.rs` 衝突，platform 不合併。這是合併 v0.3.0 系列的阻礙，所以當成急件，開第 4 個 swe：swe-33（w1A:p2X）在原 worktree `wt/B1-swe-16` 執行 `git merge main`，照 01526fb 的方式解決衝突，再更新 PR #7，之後重新 review。
- B2、B-INJECT、B3 的分支都包含 B1 的舊 commit。B1 合併後，它們和 main 的合併基底是 B1 的 tip，預期不會再衝突。如果衝突，再由 swe 合併 main。
- B4（PR #38）review FAIL：恢復播放時會送 `keepAlive`，違反 B0 3.2。已退回 swe-32。
- 名額 4（含急件）：swe-29 B3-PLAY、swe-31 TD-AUDIO-SWITCH-GAP、swe-32 B4、swe-33 B1 衝突。

### lead 紀錄（2026-12-14）：B1、B4、TD-AUDIO-SWITCH-GAP PASS，TD-SWITCH-END 派工

- B1（PR #7，swe-33 解決衝突後）review PASS。platform 依序合併 B1 → B2 → B-INJECT → B3 → B4。
- B4（PR #38）第 2 輪 PASS，排在 B3 之後合併。
- TD-AUDIO-SWITCH-GAP（PR #39）PASS。review N1（切換目標在片尾之後時，切換不會完成）開 **TD-SWITCH-END**（issue #40，v0.3.0），派給 swe-34（w1A:p31），基底是 TD-AUDIO-SWITCH-GAP 分支。
- B4-WIRE、G7-RETRY 等 B3-PLAY 合併後才派。
- 名額：swe-29 B3-PLAY（#32）、swe-34 TD-SWITCH-END（#40）。其他任務都在等相依，第 3 個名額暫時空著。

### lead 紀錄（2026-12-14）：G7-RETRY 派工（coordinator 巡查）

- coordinator 巡查要求補滿名額。swe-29 的 PR #41（B3-PLAY）正在 review，不關。
- **G7-RETRY**（issue #42，v0.3.0）派給 swe-35（w1A:p33），基底 B3-PLAY 分支 ebe6468。B3-PLAY 有更新時，swe-35 執行 `git merge B3-PLAY`。
  - 設計：重試時先 `finish` 舊的 engine，CDM 執行緒 join 之後，再用 B3-PLAY 的背景啟動流程建立新的 engine 與 CDM。不重用失敗的 CDM，避開 DEF-CDM-EARLY-DESTROY。
  - 同一個片名 10 s 內不重送。只有 E123 顯示重試按鈕。
- B4-WIRE 先不派：它和 G7-RETRY 都要改 `ui.rs`、`browse.rs`、`commands/play.rs` 的播放路徑，同時做會互相衝突。G7-RETRY 送審後再派。
- 名額：swe-29 B3-PLAY（review 中）、swe-34 TD-SWITCH-END、swe-35 G7-RETRY。

### lead 紀錄（2026-12-14）：B3-PLAY 交 platform、派 B4-WIRE

- B3-PLAY（issue #32，PR #41）第 3 輪 review PASS（aa4b62d：merge main 與 review N5）。已交 platform 合併。swe-29 與 review tab 已關。
- B4-WIRE：issue #43 派給 swe-36（w1A:p36），worktree `wt/B4-WIRE-swe-36`，基底 B3-PLAY aa4b62d，lead 建空檔 `src/playreport.rs`（9399552）。
  - 原本約定等 G7-RETRY 送審後才派。提前的理由：swe 名額空出 1 個，沒有其他 Pending 任務。
  - 降低衝突的做法：主要邏輯放 `playreport.rs`；`browse.rs`、`ui.rs` 只改開始與結束的呼叫點；E123 與重試的程式碼歸 G7-RETRY。
  - bookmark 起點用 `Engine::start` 後 `Engine::seek`，不改 engine。`--fake` 用只寫 log 的 sender。
  - B3-PLAY 合併後，swe-35、swe-36 各自 `git merge main`。

### lead 決定 47：`test-seek` 的 `superseded=1` 行怎麼判定

- `superseded=1` 的意思（`engine.rs` `EventReport.superseded`）：這個事件還沒完成，下一個跳轉或切換音軌就來了。「完成」包括恢復播放後 2 s 的同步取樣，所以 `superseded=1` 的行有 2 種：
  - A：`resume_ms` 有數字。恢復播放已經發生，只是 2 s 的同步取樣沒做完。
  - B：`resume_ms=-`。還沒恢復播放，下一個事件就來了。
- 決定（G6-SEEK 條件 1、2 與之後所有用 `test-seek` 判定時間的條件）：
  1. A 類：`resume_ms` 計入判定，上限照原規則（fragment 開頭 ≤ 1000 ms，其他 ≤ 3000 ms）。理由：從呼叫到恢復播放的量測已經完整。
  2. A 類的 `sync_p95_2s` 不計入同步條件。理由：取樣不滿 2 s。
  3. B 類：不計入，但要檢查腳本間隔。從這一行的跳轉到下一個事件的腳本間隔 ≥ 該目標的上限（1000 或 3000 ms）時，表示超過上限還沒恢復，判 FAIL。間隔小於上限時，記為「無法量測」，報告列出筆數。
  4. B 類的筆數超過該次總筆數的 20% 時，量測不成立，調整腳本間隔後重跑。
- 報告：`superseded=1` 的行照常列出，標示 A 或 B 類，判定欄依上面規則。
- 不改程式。DEF-SEEK-FROM（issue #49）修好後，A、B 類的 `from` 都有數字，條件 2 的時鐘變化照常計算。

### lead 決定 48：要 cherry-pick 到 release 的修正，也列進下一版的目標任務

- 問題（platform，issue #49）：DEF-SEEK-FROM 目標 v0.2.0，要先進 main 再 pick 到 release/v0.2.0。main 的 `issue.py merge` 檢查 v0.3.0 的目標清單，DEF-SEEK-FROM 不在清單裡，所以拒絕。
- 決定：選 platform 的做法 1，不用 `--force`。
  - pm 把 DEF-SEEK-FROM 加進 `docs/releases/next.md` 的 v0.3.0 目標任務。
  - 理由：合併 commit 在 main 的 first-parent 鏈上，v0.3.0 切線時 `release.py` 會把它列成 v0.3.0 的任務（lead 決定 46）。列進清單，v0.3.0 的 promote 條件（每個任務都有 qa 報告與 pm 判定）才一致。`--force` 會讓清單和實際內容不一致。
  - 之後規則：目標是已切線版本的修正，pm 登錄時同時列進下一版的目標任務。
- 流程：pm 更新 next.md → platform `issue.py merge 51` → `release.py pick 0.2.0 <合併 sha>`，照 issue #49 的 lead 留言解 2 處衝突。

### lead 決定 49：s3 的第 2 次 SIGINT（DEF-CTRLC-UAF 條件 2）

- 事實（`handoff/DEF-CTRLC-UAF.md` 驗收條件）：DEF-CTRLC-UAF 是 nfplay（mpv 路徑）的修正。nfplay 的設計：播放中第 1 次 Ctrl-C 結束 mpv；release 期間第 2 次只印 `finishing license release` 提示，release 照常完成；第 3 次才 `_exit(130)`。條件 2 的預期（第 2 次後仍有 `license released`）是 nfplay 的行為。
- nfview（G7-PLAY 的 `Stopper`）不同：播放中第 1 次 Ctrl-C 停止播放並開始 release，第 2 次就 `_exit(130)`（`press Ctrl-C again to quit now`）。s3 用的是 nfview-rc，照 nfview 的設計結束，不是程式缺陷。
- 判定：
  1. DEF-CTRLC-UAF 條件 2 不判 FAIL。條件是針對 nfplay 寫的，lead 把它套到 nfview 的 Netflix 播放是計畫錯誤。nfplay 的條件 2 照原計畫在 rc-2 驗收，但改成：第 2 次 Ctrl-C 只在 release 期間送 1 次，確認印出提示後 release 完成，不送第 3 次。
  2. nfview 的「第 2 次 Ctrl-C 立刻結束」會讓使用者連按 2 次時占住名額（下次 E123）。lead 建議改成和 nfplay 一致：release 期間第 1 次只印提示，再按 1 次才結束。這是行為改變，由 pm 決定是否列任務（建議 0.3.0）。
- 名額處理：12:46 起 30 分鐘不播（到 13:17），之後繼續第 4 次，出現 E123 就停止並 return。

### lead 紀錄（2026-12-14）：派工佇列

- 名額 3/3：swe-40 B4-FIX（#53）、swe-42 TD-PSS-BUDGET（#56）、swe-43 TD-SEEK-LATENCY（#57）。
- 下一個空出的名額派 DEF-NFVIEW-CTRLC2（pm 已列 0.3.0）。做法：`src/signal.rs`（或 `Stopper` 所在的模組）的計數改成「release 期間第 1 次只印提示，第 2 次才 `_exit(130)`」，play 指令與 browse 共用。
- 研究任務的量測共用 `flock ~/.cache/nfperf.lock`，同時只量 1 個，load < 4。

### lead 紀錄（2026-12-14）：DEF-BRAND-TEXT 的排序

- DEF-BRAND-TEXT 改的是 `src/bin/nfview/commands/play.rs`、`src/bin/nfview/commands/browse.rs` 的錯誤訊息字串與 `docs/usage.md`。DEF-BROWSE-CTRLC 改的是 `src/browse.rs`、`src/interrupt.rs`（`commands/play.rs` 只在需要時改 Ctrl-C 段落）。檔案和段落不重疊，可以並行，不必等 DEF-BROWSE-CTRLC。
- 名額目前 3/3（swe-42、swe-43、swe-45），下一個空出的名額派 DEF-BRAND-TEXT。基底用當時的 main，送 PR 前 `git merge main`。

### lead 決定 50：clippy 0 警告列進合併檢查

- TD-CLIPPY（issue #65，swe-47，`w1A:p30`）清掉既有警告，`engine.rs` 除外（TD-SEEK-LATENCY 正在改）。
- TD-CLIPPY 與 TD-SEEK-LATENCY 都合併後，platform 在 `tools/issue.py merge` 的檢查加 `cargo clippy --release --all-targets -- -D warnings`。之後任務的 clippy 判定只看「有沒有警告」。
- 在那之前，qa 照舊列出既有警告。

### lead 紀錄（2026-12-14）：DEF-FLAKY-ROW 排在下一個名額

- 名額 3/3（swe-42、swe-43、swe-49）。DEF-FLAKY-ROW 排在下一個空出的名額，不開第 4 個：load 約 30，多 1 個 build 會讓 2 個量測任務更晚開始，而 platform 遇到偶發失敗可以重跑。
- 初步判斷（給 swe 參考，要確認）：`refreshed_row_empties_queue` 第 2 段在 `l.poll()` 裡啟動 row 2 的工作執行緒（FakeSource，立刻完成）。如果 `poll()` 在同一次呼叫裡繼續收通道，可能已經收到 row 2 的 `Done` 並清掉 busy，`assert!(!l.idle())` 就失敗。斷言檢查的是「row 2 有開始」，應該改成檢查有沒有開始（例如計數或 Done 的 job），不是檢查當下仍在執行。

### lead 決定 51：高負載的來源與並行 build

- pm 要求評估高負載的來源（TD-LOADGATE 列）。lead 在 2026-12-14 下午查 `ps -eo pcpu --sort=-pcpu`（16 核，1／5／15 分鐘 load 23.0／25.0／28.1）：
  - 最大的來源在本專案以外：`~/Projects/jhc-learning-game` 的多個 python3 程序（合計數百 %CPU）與它的 `jhc-server`。
  - `qemu-system-x86_64`（win11-vpn VM）約 77%。
  - Chrome 的 CDM 程序約 77%（使用者為 E123 驗收在網頁版播放）。
  - 本專案同一時間只有 1 個 `rustc`（約 100%）。
- 結論：限制本專案的並行 build 不會讓 load 降到 4 以下。不加並行 build 的限制。
- 做法：
  - 量測一律經 `tools/lowload.sh`（TD-LOADGATE），等到 load 真的低才量，`lowload=0` 的結果不採用。
  - 本專案自己的部分：量測期間（拿著 `nfperf.lock` 時）其他 swe 不要開始 `cargo build`。lowload.sh 合併後，lead 在派工單加這條規則。
  - 其他專案的負載不由本專案控制。量測一直等不到低負載時，lead 通知 coordinator，請使用者安排一段低負載的時間。

### lead 紀錄：DOC-MEASURE 派工、決定 51 生效（2026-12-14）

- TD-LOADGATE 已合併（b502547）。決定 51 的派工規則生效：拿著 `nfperf.lock` 量測時，其他 swe 不開始 `cargo build`。之後的派工單都寫這一條。已通知 swe-42、swe-43 合併 main 並改用 `tools/lowload.sh`。
- DOC-MEASURE 派給 swe-52（issue #75），文件位置 `docs/workflow/measure.md`。只整理既有規則，矛盾列在「待決定」一節。

### lead 決定 52：E123 驗收（REQ-PLAY-080、085）改用注入，真實帳號 E123 選做

- 2026-12-14 qa 在網頁版播 2 個串流時執行 e1 兩次（第 2 次 14:27:03），都沒有 E123，license 正常取得與釋放。帳號的同時串流上限可能是 4 個，或網頁播放當時已暫停。
- 注入已經存在，不用新增：`NFVIEW_FAKE_E123=<n>`（`src/testcontent.rs`，`docs/usage.md`）。只對公開測試內容有作用，不送請求到 Netflix。G7-RETRY 已用它驗過重試畫面與流程（`docs/qa/G7-RETRY.md`）。
- 技術判斷：
  - 注入涵蓋 E123 之後的路徑：中文訊息、結束、license 狀態、「重試」按鈕、同一個程序內重新取得 license。
  - 注入不涵蓋「Netflix 真正的 E123 回應被解析成 E123」這一段。這一段只能用真實帳號驗證。
- 做法：
  - REQ-PLAY-080、085 的畫面與重試，用 `NFVIEW_FAKE_E123` 在測試內容上驗收。
  - 真實帳號 E123 改為選做。使用者確認串流上限並在上限個裝置同時播放後，coordinator 通知 lead，lead 再排 e1、e2。
  - 驗收條件的文字寫的是「先在網頁版播放占住名額」。改不改條件由 pm 與 sa 決定，lead 只提出技術判斷。
- qa 先恢復 G7-PLAY 原排程（租約到 15:50）。

### lead 決定 53：`docs/workflow/measure.md` 第 7 節「待決定」6 項

來源：PR #76（DOC-MEASURE，head de49524）第 7 節。這裡的「判定量測」指用來判定效能類驗收條件的量測，例如 CPU、記憶體、丟棄畫面、跳轉時間。功能測試不算。

1. **`partial=1`：** 不用來判定 REQ-PLAY-100、101、REQ-BRW-062。`partial=1` 表示程序在量測中結束，樣本數比要求的少。重跑，播放時間加長。結果只記錄在報告裡。
2. **`lowload.sh` 與 `measure.sh` 的組合：** 播放和量測寫在同一個指令裡，整個交給 `lowload.sh` 執行。這樣等鎖與等 load 的時間不會吃掉播放時間。播放時間 ≥ 啟動等待秒數 + 量測秒數 + 10 秒。`docs/test-reports/B3-PLAY.md` 的「多 15 s 以上」是舊版 `measure.sh` 的注意事項，不再適用。
3. **`pending=1` 與 `[ui]` 的 `superseded`：**
   - `[ui] ... seek done` 行的單字 `superseded` 和 `test-seek` 的 `superseded=1` 意思相同，套用決定 47 的 A 類、B 類規則。
   - `pending=1` 的行（程式結束時事件還沒完成）不計入，也不算 FAIL。`pending=1` 與 B 類合計超過 20% 時整次重跑。
4. **視窗不可被蓋住：** 不再需要。量測一律經 `tools/headless.sh`，私有顯示上沒有其他視窗。這條只適用於使用者桌面上的手動測試，本專案不在桌面測試。
5. **`regress.sh` 的 REQ 編號：** 腳本的 `REQ-PLAY-112` 是標錯，要改成 REQ-PLAY-102。`test-play 30` 是回歸比較，不是 REQ-PLAY-102 的驗收（驗收要 60 秒），維持 30 秒。請 pm 登錄 1 個小任務改這行說明。
6. **負載門檻：** 判定量測一律經 `tools/lowload.sh`，用預設 `--max 4`，不可調高。`lowload=0` 的結果不採用。`--wait` 逾時一直等不到低負載時，照決定 51 通知 coordinator。功能測試不需要 lowload。

後續：pm 判斷是否登錄文件任務，把本決定寫進 `docs/workflow/measure.md`，並移除第 7 節對應的項目。

### lead 紀錄：DEF-E123-MSG 訊息定稿（2026-12-14）

- E123 訊息定稿：「同時播放的名額已滿（E123），無法播放。請停止其他裝置上的播放，再按「重試」。名額可能要幾分鐘才會釋放。仍然顯示這則訊息時，請再按一次「重試」。」
- swe 名額 3/3，下一個空出的名額派 DEF-E123-MSG。派工單要 swe 列出沒有「重試」按鈕卻會顯示這則訊息的路徑。

### lead 紀錄：G6-SEEK Redo 的重派方式（2026-12-14）

- pm 判 G6-SEEK Redo（v0.2.0，跳轉時間超標，f628b37）。
- TD-SEEK-LATENCY（swe-43，issue #57）只做研究與量測，不是修正。它完成後（`docs/perf/seek.md`），lead 從它列的改法中選 1 個，另開修正任務派 swe。
- 修正合併後，qa 用 main 依 `docs/workflow/measure.md` 重測 G6-SEEK 的條件（判定量測一律經 `tools/lowload.sh`）。G6-SEEK 與修正任務排進下一版，由 pm 登錄目標版號。

### lead 決定 54：沒有 DRM 的內容可以用 libav 解碼

- 來源：使用者把「沒有 DRM 的內容能不能不走 CDM、改用 libav 直接解碼」交給 lead 與 sa 決定（coordinator 轉達，2026-12-14）。加密內容的界線不變。
- 決定：可以，條件如下。
  1. **只限完全沒有加密的串流。** 判斷依據是串流本身，不是服務名稱或設定：
     - MP4／DASH：沒有 `pssh`、`tenc`、`sinf`、`encv`、`enca`，manifest 沒有 `ContentProtection`。
     - HLS：沒有 `#EXT-X-KEY` 與 `#EXT-X-SESSION-KEY`，或它們的 `METHOD` 是 `NONE`。
     - 判斷寫成 1 個函式，有單元測試。任何 1 項加密訊號出現，就只能走 CDM 的路徑。
  2. **有加密的內容一律不用 libav 解密或解碼。** 包含非 DRM 的加密（HLS `AES-128`、`SAMPLE-AES`、ClearKey）。這些方式要程式自己拿到內容金鑰，違反「不取出金鑰」。遇到時判定「不支援」，顯示錯誤，不嘗試。
  3. **不改道。** 服務對這部片提供的是加密串流時，CDM 路徑失敗就是失敗。不改用 libav，也不另外尋找不加密的串流來繞過。
  4. **其他界線照舊：** 解碼後的畫面與音訊只留在程序記憶體中，不寫檔，不經管線送到其他程序。只接有正式授權的服務。
  5. **廣告：** 服務在串流中插入的廣告（SSAI）照原樣播放。不移除、不跳過、不改寫廣告片段。
- 影響：Tubi 等免費服務、YouTube 一般影片可以排研究。研究範本加 1 項：「每種內容的加密狀態，與判斷方式」。engine 要新增 libav 視訊解碼的路徑，列在第 1 個用到它的服務的開發任務裡，CPU 成本在該任務量測。
- sa：修改 AGENTS.md 硬界線與需求的文字。`docs/multiservice/plan.md` 第 10 節由 lead 更新。
- 補充（採用 sa 提案，`handoff/KICKOFF-sa.md`「sa 提案給 lead（沒有 DRM 的內容改用 libav 解碼）」）：
  - 加密標示加上分段的 `senc`。manifest 與分段都要檢查。
  - 整部片同一條路徑：只要有 1 個分段或 manifest 有加密標示，整部片走 CDM。Widevine 內容開頭不加密的分段（clear lead）也走 CDM，不改走 libav。播放中不切換路徑。
  - 不把分段存到磁碟。
  - log 的 `[video]` 行印 `path=cdm` 或 `path=clear`（採用這個名稱），qa 與 review 用它檢查。
  - 相依套件：沿用現有的 libav 繫結，不加新套件，不加 feature flag。判斷函式與 `path=` 欄位是 engine 的一般功能，不依服務開關。
  - AGENTS.md 的文字採用 sa 的建議文字。

### lead 紀錄：研究任務佇列（2026-12-14）

- 派工順序（swe 名額空出時，依序取第 1 個沒有相依的任務）：
  1. D0（Disney+，0.4.0，也是研究範本的來源）。
  2. P0（Netflix 設定檔，0.4.0）。
  3. TD-MULTISRC（0.4.0，等 DEF-SUB-BG、DEF-RELEASE-LOG 合併）。
  4. R-prime → R-hbomax → R-viki → R-tubi → …（依 `docs/multiservice/roadmap.md` 3.2 節，一次最多 1 個，等 D0 完成、研究範本寫好才開始）。
- v0.3.0 的任務（G6-SEEK-FIX2 等）永遠排在這個佇列前面。

### lead 決定 55：平台 DRM 的硬界線

- 來源：使用者要做全原生 player（coordinator 轉達，2026-12-14）。pm 要求 lead 與 sa 改界線：平台 DRM（MediaDrm、FairPlay、PlayReady、EME）把解密後的資料送進平台的受保護解碼器，和現在的「影片只走 CDM `DecryptAndDecodeFrame`」不同。規畫見 `docs/platforms/plan.md`。
- 決定：允許平台 DRM，條件如下。
  1. **加密影片只走 2 種路徑：**
     - Widevine CDM 函式庫的 `DecryptAndDecodeFrame`（Linux 現況；Windows、macOS 如果研究可行）。
     - 平台的受保護播放管線：Android 的 MediaDrm 加 MediaCodec（MediaCrypto）或 Media3；Apple 的 AVContentKeySession 加 AVPlayer；Windows 的 Media Foundation 加 PlayReady；Tizen、webOS 的 EME 加 `<video>`；Roku 的平台播放器。
  2. **不用會把解密後的樣本交回程式的 API。** 例如 Android `MediaDrm.CryptoSession` 的解密函式、CDM 的影片只解密路徑。
  3. **不偽造身分。** 不偽造官方 App 的 App id、簽章或憑證，不偽造裝置資訊、安全等級、VMP 簽章。服務的 license 伺服器拒絕時，該平台判定不可行。
  4. **其他界線照舊：** 不取出、不印出、不儲存金鑰。程式拿到的解碼後畫面只留在本程序記憶體中（路徑 B、C 的畫面不會回到程式）。介面不放商標。沒有加密的內容照 lead 決定 54。
- sa：修改 AGENTS.md 硬界線與需求的文字。lead 的規畫寫在 `docs/platforms/plan.md` 第 3 節。
- 補充（使用者，2026-12-14）：Linux 優先。Linux player 的任務（v0.3.0、v0.4.0、多服務、設定檔）永遠排在平台研究前面。其他 9 個平台的 `X0-<平台 id>` 依市佔率由高到低，順序以 pm 更新的 roadmap 與 `docs/platforms/plan.md` 為準。研究名額照 pm 的決定（`R-*` 與 `X0-*` 是否共用）。
- 更新（pm，57c5140）：研究名額 2 個，不共用：服務研究 1 個（D0、P0、`R-*` 依序），平台研究 1 個（`X0-android` → `X0-ios` → `X0-windows` → `X0-androidtv` → `X0-firetv` → `X0-tizen` → `X0-macos` → `X0-webos` → `X0-roku` → `X0-tvos`）。研究名額也占 swe 名額（最多 3 個）。swe 名額空出時，開發任務優先（G6-SEEK-FIX2、TD-MULTISRC 等），沒有可派的開發任務時才派研究，同時最多 1 個服務研究、1 個平台研究。

### lead 決定 56：「不偽造身分」的範圍，與現有 Linux 路線的關係

- 來源：coordinator 要求釐清（2026-12-14）。現況：`src/msl.rs:18` 的 `UA` 是 Linux 上的 Chrome（`X11; Linux x86_64 ... Chrome/108`）。ESN 用網站給網頁用戶端的前綴，後段是每次握手新產生的亂數（`src/msl.rs:305`），和瀏覽器的做法相同。CDM 是 Chrome 在 Linux 上的 Widevine CDM，沒有修改，安全等級 L3。
- 判定：**現有 Linux 路線不算偽造身分。** 理由：
  1. 本程式實作的是網頁用戶端的公開協定，用的是網頁用戶端的 CDM。服務看到的身分（Linux 上的 Chrome、網頁 ESN、L3 CDM）和實際的執行環境一致。
  2. 裝置證明（CDM 的憑證與 license 請求的簽章）由未修改的 CDM 自己產生，本程式不碰。
  3. 服務依這個身分給的條件（例如 Linux 網頁版的解析度上限）照單全收。
- 界線的範圍：

| 可以 | 不可以 |
|---|---|
| 使用服務網頁用戶端的公開協定（瀏覽器實際送出的請求格式）。 | 假冒官方 App：App id、App 簽章或憑證、App 專用的 API 金鑰或端點身分。 |
| 使用未修改的 CDM 或平台 DRM。裝置證明由它們自己產生。 | 修改 CDM 或平台 DRM、竄改它們的輸出，或偽造 VMP 簽章。 |
| User-Agent 寫實際使用的瀏覽器家族與實際的作業系統。用 Chrome 的 CDM 時寫 Chrome。在 Linux 上執行時寫 Linux。 | User-Agent 或其他欄位宣稱不同的作業系統或瀏覽器，換取較高的解析度或不同的待遇（例如在 Linux 上宣稱 Windows 或 Edge）。 |
| ESN 用服務給該類用戶端的前綴，後段照該用戶端的規則產生。 | 使用其他裝置類型、特定型號或認證裝置的 ESN 前綴（例如電視、Android 裝置的前綴）。 |
| 原生平台（Android、Apple 等）：照該平台瀏覽器的公開協定與平台 DRM，身分欄位寫實際的作業系統。服務只接受官方 App 時，判定不可行。 | 宣稱較高的安全等級、HDCP 等級或裝置能力。 |

- `UA` 的版本號（Chrome 108）只是相容性用的字串，不影響身分類別。之後更新版本號可以，作業系統與瀏覽器家族不可以改。
- sa：把上表寫進 AGENTS.md 硬界線（精簡成 2～3 行並引用本決定）與 `docs/requirements/platforms.md` 的共通界線。
- 確認（回覆 sa，914403f）：sa 寫進 AGENTS.md 與 REQ-XPL-025 的解釋，lead 確認採用，「待 lead 確認」可以移除。
- 「串流規格不超過網頁用戶端在該平台能取得的規格」的意思（lead 定義）：
  - 判斷對象是**用戶端宣告的能力**，也就是 manifest 請求的 `profiles`。不宣告該平台的網頁用戶端沒有的編碼能力（例如 Linux 上的 Chrome 沒有 HEVC、HDR、AV1 高階、Dolby 多聲道）。
  - 伺服器依這個身分回傳的串流與 license，照單全收。伺服器給哪個解析度，就是服務對這個身分的決定，不算超過。程式不為了更高解析度改宣告能力或身分。
  - 官方網頁介面自己加的限制（例如畫面上的畫質選單）不是 license 規則，不在這條範圍內。
- 現況核對：`src/msl.rs:469-475` 的 `profiles` 是 H.264 main 與 high（到 L4.0）、VP9 profile 0、HE-AAC 雙聲道、`webvtt-lssdh-ios8`、BIF。和參考實作在 Linux 上的預設組合相同（`docs/player/msl.md` 8.3 節：VP9 profile 2、HEVC、AV1 關閉），都是 Linux 上 Chrome 能解碼的格式。沒有宣告 HEVC、HDR、AV1、多聲道。`src/netflix.rs:396` `MAX_HEIGHT = 1080` 是從伺服器回傳的串流中選擇的上限，不是宣告。結論：Linux 版在範圍內。
- 之後新增 `profiles`（例如 AV1、多聲道）前，先確認 Linux 上的 Chrome 也宣告這些能力，寫進派工單，review 檢查。

### lead 紀錄：nfperf.lock 被 sccache server 占住（2026-12-14 18:2x）

- 現象：所有量測卡在等 `nfperf.lock`。`/proc/locks` 的持有者 pid 23721 已經結束，但 sccache server（pid 50018）的 fd 3 指向這個鎖，鎖一直沒有釋放。swe-58 回報（swe-58 scratchpad `nfperf-lock-leak.md`）。
- 根因：有人用 `flock ~/.cache/nfperf.lock cargo build` 包住 build（swe-42 的 `progress3.md`：「build 包在 `flock nfperf.lock` 裡」）。`flock <檔案> <指令>` 預設把鎖的 fd 留給指令。cargo 啟動的 sccache server 變成常駐程序，繼承了這個 fd，所以 build 結束後鎖仍在。`tools/lowload.sh` 已經對指令關閉鎖的 fd（`{lfd}>&-`），沒有這個問題。
- 處理：等目前的 build 結束後，lead 執行 `sccache --stop-server`，再從沒有鎖 fd 的環境用 `SCCACHE_IDLE_TIMEOUT=0` 啟動常駐的 sccache server，之後的 build 共用它，不會在鎖底下產生新的 server。
- 規則（補充決定 51）：
  1. build 不拿 `nfperf.lock`。build 前只檢查：`flock -n ~/.cache/nfperf.lock true`，失敗就等。
  2. 量測一律用 `tools/lowload.sh`。不要直接用 `flock <檔案> <指令>`；非用不可時加 `-o`（`flock -o`，執行指令前關閉鎖的 fd）。
  3. 舊派工單寫的 `flock ~/.cache/nfperf.lock <指令>` 改成 `tools/lowload.sh -- <指令>`。

### lead 決定 57：TD-ONEBIN（nfplay 併入 nfview）的版本、拆分與指令去留

背景：使用者決定合併成 1 個執行檔（coordinator 轉達，2026-12-14，backlog TD-ONEBIN 列）。

**版本：** 0.4.0。0.3.0 範圍已凍結。0.3.0 切線前，可以先開發、審查。

**指令去留：**
- `login`：搬進 nfview，指令是 `nfview login`。M5 的重新登入也用它。
- mpv 播放指令（`play` 與 `test-play`）：移除。nfview 的 `play` 已經是產品的播放路徑。mpv 路徑重複處理 license 與訊號（DEF-RC2-SIGINT 是例子），維護成本高。
- 移除 mpv 播放，連帶移除 `src/player.rs` 的 libmpv 程式（`#[link(name = "mpv")]`、`play`、`initialize`、`reclaim_signals` 等）。nfview 仍在用的部分保留，例如 `set_license_held`、`spawn_cdm`。swe 用 `rg` 確認呼叫點。
- POC 測試指令（`test-license`、`test-decrypt`、`probe`、`bench`）：只給開發用。檔案改名為 `src/bin/nfpoc.rs`，執行檔名稱是 `nfpoc`。release 不安裝 `nfpoc`。
- `nfplay`：0.4.0 只留相容外殼，release 安裝成 `~/.local/bin/nfplay`。
  - `nfplay login`：印 1 行提示「改用 nfview login」，再執行 `nfview login`。
  - 其他子指令：印 1 行提示（改用 nfview 的哪個指令），結束碼 2。
  - 移除外殼的版本由 pm 決定，lead 建議 0.5.0。
  - 外殼用 shell 腳本，由 `tools/release.py` 產生。不另外寫 Rust 執行檔。

- nfview 現有的 `test-*` 指令留在 nfview。說明分 2 段：第 1 段只列使用者指令（`login`、`browse`、`play`、`catalog`），第 2 段標「開發用」，列 `test-*`。

**和 sa 需求的對應（`docs/requirements/cli.md`，ea69c5b）：**
- REQ-CLI-010：照上一項分 2 段，TD-ONEBIN-SPLIT 做。
- REQ-CLI-011 的移除清單：nfplay 的 `play`、`test-play`。其他指令的去處：`login` 到 `nfview login`。`test-license`、`test-decrypt`、`probe`、`bench` 到開發用執行檔 `nfpoc`。
- REQ-CLI-021、022：不適用（目錄沿用）。

**資料目錄：** 0.4.0 不搬。
- `~/.config/nfplay/`（cookie、MSL 金鑰）與 `~/.local/share/nfplay/cdm` 的路徑不變。搬移有讓使用者重新登入的風險，好處只有名稱一致。
- nfview 自己的新設定照舊放 `~/.config/nfview/`，例如 `services.json`。
- 之後要搬時另開任務。做法：新位置沒有、舊位置有，就搬過去。

**拆分（依序，每項 1 個 swe）：**
1. **TD-ONEBIN-LOGIN**：新增 `src/bin/nfview/commands/login.rs`，呼叫 `netflix::login`。`docs/usage.md` 寫 `nfview login`。這一步不改 `nfplay login`。
2. **TD-ONEBIN-SPLIT**：依賴 1。
   - `src/bin/nfplay.rs` 改名為 `src/bin/nfpoc.rs`，刪掉 `login`、`play`、`test-play`。
   - 刪掉 `netflix.rs` 的 mpv 播放入口與 `player.rs` 的 libmpv 程式。
   - nfview 的行為不變：`tools/regress.sh` 全部 PASS。`cargo test` 只少掉已刪功能的測試，PR 列出清單。
3. **TD-ONEBIN-TOOLS**：依賴 2。
   - `tools/release.py`：`BINS` 只留 `nfview`。產生 `nfplay` 外殼。`-rc` 連結只留 `nfview-rc`，`nfplay-rc` 也換成外殼。
   - `tools/nflease.py`：核准訊息的播放指令改成 `nfview play <id>`。
   - `tools/hooks/display_guard.py`：`NETFLIX` 規則改成比對 `nfview(-rc)? play <Netflix id>`。公開測試內容不需要租約。
   - `docs/usage.md`。
   - `AGENTS.md` 的 nfplay 字樣：coordinator 修改，lead 列出要改的行。

**和其他任務的順序：**
- M5 依賴 TD-ONEBIN-LOGIN。
- TD-ONEBIN-SPLIT、TD-ONEBIN-TOOLS 和 TD-MULTISRC 改的檔案不同，可以並行。
- TD-ONEBIN-LOGIN 排在 TD-MULTISRC 之後的下一個空名額。

**對 qa 測試項目的影響：** mpv 播放移除後，下列 rc 套件項目改用 nfview 或刪除，由 pm 與 qa 決定：
- DEF-CTRLC-UAF 條件 2。
- DEF-EXIT-SEGV。
- DEF-RC2-SIGINT。
- G7-NET、G7-NET2 的 nfplay 項目。

nfview 的 Ctrl-C 與 license 釋放仍要測。

**決定 57 補充（回覆 sa，1feda52）：瀏覽頁進入播放也要租約**

- 現況：`display_guard.py` 的 `NETFLIX` 規則只比對 nfplay 的 play。nfview 用真實帳號播放（`play <Netflix id>`，或 `browse` 不加 `--fake` 再選片）都不經過租約檢查。這是現有的漏洞，不是 TD-ONEBIN 才有。
- 決定：TD-ONEBIN-TOOLS 的 `NETFLIX` 規則比對以下 2 種指令（含 `-rc`）：
  1. `nfview play <id>`，`<id>` 不是公開測試內容。
  2. `nfview browse`，沒有 `--fake`。
- `browse --fake` 與 `test-*` 不需要租約。
- 規則要有測試：上面 2 種指令擋下，`browse --fake`、`test-play` 放行，經 `nflease.py run --` 的指令放行。
- TD-ONEBIN-TOOLS 合併前，qa 用真實帳號執行 `nfview browse` 時照舊先申請租約。這條已是 AGENTS.md 的規則，不另外改。

### lead 決定 58：TD-RENAME（改名 omniplay）的拆分、目錄搬移，與 TD-ONEBIN 的合併

背景：使用者決定改名為 omniplay（coordinator 轉達，2026-12-14，backlog TD-RENAME 列，e8225af）。本決定取代決定 57 的「資料目錄」一節與拆分一節。決定 57 的指令去留不變，只把 `nfview` 換成 `omniplay`。

**名稱對照（0.4.0 起）：**
- crate（package 與 lib）：`nfplay` 改成 `omniplay`。程式碼的 `use nfplay::` 改成 `use omniplay::`。
- 使用者執行檔：`omniplay`。原始碼目錄 `src/bin/nfview/` 改成 `src/bin/omniplay/`。
- 開發用執行檔：`nfpoc`，照決定 57，不安裝。
- 指令：
  - `omniplay` 不帶參數：選片畫面（現在的 `browse`）。`omniplay browse` 保留為同義指令。
  - `omniplay play <網址或 id>`：依網址選服務。目前只認 Netflix 的網址（`/watch/<id>`、`/title/<id>`）。只給數字 id 時當作 Netflix，和現在相容。不認得的網址印 1 行錯誤，結束碼 2。
  - `omniplay login <服務>`：目前只有 `netflix`。沒給服務或服務不認得時，列出可用的服務，結束碼 2。
  - 說明分 2 段：使用者指令、開發用（`test-*`）。
- 給使用者的環境變數改成 `OMNIPLAY_` 開頭，例如 `OMNIPLAY_SUB_BG_OPACITY`。舊名稱（`NFVIEW_SUB_BG_OPACITY`）到 RMSHELL 之前仍有效，新舊都有時用新的。
- 開發與測試用的環境變數（`NFVIEW_FAKE_*`、`NFVIEW_INJECT_*`、`NFVIEW_UI_SCRIPT` 等）不改名。理由：qa 腳本、regress 與文件大量使用，改名沒有使用者價值。
- log 的字串不改，`tools/regress.sh` 的比對照舊。
- `tools/nflease.py` 的狀態目錄 `~/.local/state/nfplay` 不改（開發工具，使用者看不到）。

**資料目錄：搬移（取代決定 57）。** 方法是同一檔案系統內的 `rename`，加舊路徑的符號連結。不複製，不讀內容。

| 舊路徑 | 新路徑 |
|---|---|
| `~/.config/nfview/`（如果存在） | `~/.config/omniplay/` |
| `~/.config/nfplay/`（cookie、MSL 金鑰） | `~/.config/omniplay/netflix/` |
| `~/.local/share/nfplay/`（含 `cdm`） | `~/.local/share/omniplay/` |
| `~/.cache/nfview/`（海報、目錄快取） | `~/.cache/omniplay/`，不搬，舊快取留著，重新下載 |

（都以 `XDG_CONFIG_HOME`、`XDG_DATA_HOME`、`XDG_CACHE_HOME` 為準。）

規則：
1. 啟動時檢查，依表格順序做。新路徑不存在、舊路徑是真的目錄（不是符號連結）時才搬。
2. 搬完在舊路徑建符號連結，指向新路徑。v0.2.0、v0.3.0 的執行檔與 rc 經連結照常使用，不需要重新登入。
3. 新舊路徑都存在時，用新路徑，stderr 印 1 行警告，不合併。
4. `rename` 失敗時（例如 `EXDEV`、權限），繼續用舊路徑，stderr 印 1 行警告。
5. 權限不變（`rename` 保留 600 與 700）。
6. log 只記結果，例如 `migrate config ok` 或 `migrate config skipped reason=...`。不記檔名以外的內容，不讀檔案內容。
7. 測試用暫時目錄當 `HOME` 與 `XDG_*`，放假的檔案。不碰真的 `~/.config/nfplay/`。

觸發搬移的指令（REQ-CLI-055）：`omniplay` 的每個指令啟動時都先做搬移檢查，含外殼轉過來的執行。`nfpoc` 不搬移，路徑用「新路徑存在就用新的，否則舊路徑存在就用舊的，都沒有就用新的」。

搬移的時機：qa 第 1 次用 0.4.0 的 rc 時會搬真的目錄。qa 在那之前確認沒有正在播放的程序。

**拆分（0.4.0，取代決定 57 的拆分）：**

| 任務 | 內容 | 依賴 |
|---|---|---|
| TD-RENAME-CRATE | crate、執行檔、`src/bin/omniplay/` 改名，`use` 路徑、視窗標題與 app id。不改行為。機械式修改。 | 無 |
| TD-RENAME-CLI | 取代 TD-ONEBIN-LOGIN。`login <服務>`、`play <網址>`、不帶參數進選片畫面、說明分 2 段、`OMNIPLAY_` 環境變數。 | CRATE |
| TD-ONEBIN-SPLIT | 照決定 57：`nfpoc`、移除 mpv 播放與 libmpv。說明分 2 段移到 CLI。 | CRATE |
| TD-RENAME-DIRS | 上面的目錄搬移。 | CRATE |
| TD-ONEBIN-TOOLS | 照決定 57 與補充，名稱改成 omniplay。見下方。 | CLI、SPLIT、DIRS |
| TD-ONEBIN-RMSHELL（0.5.0） | 併入 `nfview` 外殼的移除：`nfplay`、`nfplay-rc`、`nfview`、`nfview-rc` 都移除。舊路徑的符號連結保留，另由 pm 決定何時移除。 | 0.5.0 |

TD-ONEBIN-TOOLS 的範圍：
- `tools/release.py`：安裝到 `~/.local/opt/omniplay/<版本>/`，連結 `~/.local/bin/omniplay`、`omniplay-rc`。外殼：`nfplay`、`nfplay-rc`、`nfview`、`nfview-rc`。
  - `nfview` 外殼印 1 行提示，再用相同參數執行 `omniplay`。
  - `nfplay login` 外殼執行 `omniplay login netflix`。nfplay 其他子指令照決定 57，提示後結束碼 2。
  - 已安裝在 `~/.local/opt/nfplay/` 的舊版不搬。
- `tools/nflease.py`、`tools/hooks/display_guard.py`：比對 `omniplay`，也比對外殼名稱。決定 57 補充的租約規則照舊。
- `tools/headless.sh`、`tools/regress.sh`、`tools/measure.sh` 的範例與預設路徑。
- `docs/usage.md`。
- 不改：`docs/requirements/`（sa）、`AGENTS.md`（coordinator）、舊的報告與交接單（歷史紀錄）。lead 派工時列出 AGENTS.md 要改的行。

**和其他任務的順序：**
- TD-RENAME-CRATE 是 0.4.0 的第 1 個程式任務，下一個空名額就派。檔案改名會和其他開著的分支衝突，所以範圍只限機械式修改，要快做快合。
- TD-MULTISRC 在 CRATE 合併後才派，從改名後的 main 開分支。
- M5 依賴 TD-RENAME-CLI（原本依賴 TD-ONEBIN-LOGIN）。
- 0.3.0 的任務（目前開著的 TD-PSS-BUDGET、TD-SEEK-LATENCY、G6-SEEK-FIX2）不受影響。0.3.0 切線早於 CRATE 合併時沒有衝突。CRATE 早合併時，0.3.0 的修正要 cherry-pick 到 `release/v0.3.0`，platform 解衝突。
- GitHub repo 改名：v0.2.0 promote 後，platform 通知 lead，lead 通知 coordinator。

**對 sa 的需求：**
- sa 已寫 REQ-CLI-050～058（5021fb2）。REQ-CLI-055 適用（搬移）。
- REQ-CLI-055 照上面的搬移規則與觸發指令補驗收：符號連結、新舊都存在、`rename` 失敗 3 種情況。
- 050～058 沒有涵蓋的項目請補：`play <網址>` 的網址判讀與錯誤、`OMNIPLAY_` 環境變數與舊名稱相容、`nfview` 外殼轉送參數。已涵蓋的不用重寫。

**決定 58 補充（repo 改名後，2026-12-14）：** coordinator 已把 repo 改成 `wusung/omniplay`，也改了工具裡的 repo 名稱。剩下的 `netflix-player` 字樣只在 `tools/release.py`（第 2 行說明、第 292 行壓縮檔名稱）。這 2 處併入 TD-ONEBIN-TOOLS，壓縮檔名稱改成 `omniplay-<tag>-x86_64-linux.tar.gz`。已出版的 v0.2.0 壓縮檔不改名。直接下 gh 指令時加 `-R wusung/omniplay`。

### lead 決定 59：D0 結論的處理與 D1 的前提

背景：D0（issue #91，PR #92 review PASS，head 248ee07）的結論是「有條件可行」。主要工作是 HLS 與網頁用戶端的協定確認。不需要只解密的影片路徑，也不需要偽造身分。

**1. 公開的 `cbcs` 測試內容可以用。**
- D0 3.3 節的 Axinom 測試內容（shaka-player `assets.js` 列出的 Multi-DRM CBCS）算公開測試內容，和 Sintel 同等級。開發測試可以用。
- 它的測試 token 是公開值。用到時登錄在 `src/testcontent.rs`，不寫進 log。
- license 請求只送到 Axinom 的測試伺服器，不送到任何串流服務。
- 截圖 `shot=` 照公開測試內容的規則，可以用。

**2. D1 的身分條件（決定 56、REQ-XPL-025）。**
- User-Agent 與 `x-bamsdk-*` 平台字串宣告 Linux 上的 Chrome。
- 不用 D0 0.2 節列出的 Android TV 的 client id、UA、裝置與 App id。
- 網頁用戶端在 Linux 只給 480p 時照樣接受，不改宣告的作業系統或裝置。

**3. 實測 T1、T2、T4 由使用者在自己的 Chrome 做。**
- 這 3 項要開 Disney+ 網頁版。T2、T4 要帳號。agent 不送請求到 Disney+ 的網域，所以交給 coordinator 請使用者做。
- 只記名稱與結構（網址路徑、header 名稱、欄位名稱、`METHOD`、`EXT-X-MEDIA` 的 `TYPE`、`CODECS`、`LANGUAGE`）。不記 API 金鑰、token、cookie、email 的值。
- T2 的 `METHOD` 是 `SAMPLE-AES`（`cbcs`）時，T5 變成 D1 的前提。

**4. D1 的拆分方向（T1、T2 結果出來後定案）。**
- D1-HLS：engine 加 HLS 解析與分段下載，`cbcs` 路徑用 Axinom 內容測試（T5）。不需要帳號，可以最先做。
- D1-LOGIN：`omniplay login disney`，token 更新。依賴 TD-RENAME-CLI 與 T1。
- D1-CATALOG：目錄 API 接到 TD-MULTISRC 的 `Source`。依賴 TD-MULTISRC。
- D1-PLAY：播放、license、release、進度回報。依賴 D1-HLS、D1-LOGIN。
- Disney+ 設定檔：依 plan.md 第 8 節，接到 P1 的共用選單。
- 只支援無廣告方案（D0 判定 SGAI 不支援，決定 54 不跳過廣告）。

**5. 研究範本。** D0 合併後，lead 把 9 個問題與第 12 節的實測表整理成 `docs/multiservice/research-template.md`，之後的 `R-<服務>` 照它做。

**決定 59 補充：** D1-HLS 在 TD-RENAME-CRATE 合併後派。理由：要新增 `src/bin/nfview/commands/` 的測試指令，和 CRATE 的目錄改名衝突。

### lead 決定 60：D1-HLS 的公開測試內容與開發指令（回覆 sa，a2893d4）

來源：shaka-player `demo/common/assets.js`（commit `052bd0cd8c43`）。lead 已讀過 2 份主播放清單與 1 份分段清單（只讀播放清單，沒有下載分段或 license）。

**1. HLS `cenc` 內容（REQ-DSN-022、023、025）：Angel One**
- 主播放清單：`https://storage.googleapis.com/shaka-demo-assets/angel-one-widevine-hls/hls.m3u8`。
- license：`https://proxy.uat.widevine.com/proxy`（Widevine 的公開測試伺服器，不需要 token）。
- 內容特性：
  - `METHOD=SAMPLE-AES-CTR`（`cenc`），Widevine `pssh` 在 `EXT-X-KEY` 的 data URI。
  - 前 2 個分段沒有加密，接著 `EXT-X-DISCONTINUITY` 與 `EXT-X-KEY`。依決定 54，這是 clear lead，整部片走加密路徑，沒有加密的分段也走 CDM。
  - `EXT-X-MAP` init 分段，每個分段 4 秒。
  - 6 條音軌（含 6 聲道）、4 條 WebVTT 字幕（`SUBTITLES` 群組，分段的 `.vtt`）。
- 用途：分段下載、`EXT-X-DISCONTINUITY` 的時間軸、跳轉、字幕合併。

**2. HLS `cbcs` 內容（REQ-DSN-024，研究文件 T5）：Axinom**
- 主播放清單：`https://media.axprod.net/TestVectors/MultiKey/Cmaf_h264_1080p_cbcs/manifest.m3u8`（D0 寫的是同一份內容的 `manifest.mpd`，HLS 版也公開）。
- license：`https://drm-widevine-licensing.axprod.net/AcquireLicense`，要帶 `assets.js` 第 936 行起 `setExtraConfig` 裡的公開測試 token。
- 內容特性：
  - `METHOD=SAMPLE-AES` 加 Widevine `pssh`（`cbcs`）。多金鑰。
  - `EXT-X-BYTERANGE`：單一檔案，用範圍取分段。每個分段 6 秒。
- 用途：`cbcs` 的 `DecryptAndDecodeFrame` 驗證、`EXT-X-BYTERANGE`。

**3. 登錄方式**
- D1-HLS 的 swe 在 `src/testcontent.rs` 加 2 組常數（主播放清單網址、license 網址，Axinom 另加 token）。token 從 `assets.js` 複製，不寫進 log。
- 2 組都算公開測試內容（決定 59 第 1 點），可以用 `shot=`。

**4. 開發指令**
- 新增 `test-hls <cenc|cbcs> [秒數]`，檔案 `src/bin/omniplay/commands/test_hls.rs`（TD-RENAME-CRATE 合併後的路徑）。lead 派工前建好空檔與 `commands/mod.rs` 的清單項目。
- 播放與跳轉沿用 `test-play`、`test-seek` 的 `NFVIEW_UI_SCRIPT` 與 log 格式。
- 一律經主 tree 的 `tools/headless.sh` 執行。
- REQ-DSN-024 寫的「`test-video` 的 `cbcs` 版本」改成 `test-hls cbcs`。

### lead 決定 61：X0-android 結論的處理

背景：X0-android（issue #95，PR #96 review PASS，head 175bbe9）的結論是「要實測，預期不可行」。Netflix 與 Disney+ 的網頁版都不在 Android 瀏覽器播放，所以 Android 上沒有網頁用戶端的身分可以用（決定 56、REQ-XPL-025）。DRM 路徑、元件、建置、側載都可行。

**1. T1 由使用者在自己的手機做。**
- 內容：在手機的 Chrome 開 Netflix 網站，登入後播 1 部電影 30 秒，記下畫面（播放、要求下載 App、錯誤碼）。
- 會取 license，所以要租約。使用者做之前經 coordinator 向 lead 申請，lead 發給 coordinator 的 pane。播完確認 license 已釋放。
- 不記 ESN、cookie、token 的值。可以播放時，只記 ESN 的字首與 manifest 的 profiles 名稱。
- Disney+ 版的 T1 等 Disney+ 帳號與租約工具（M4）準備好再做。

**2. T1 之前不派 Android 的開發任務**（`X1-android-*`、`TD-CORE-SPLIT`）。T1 證實不能播放時，pm 依 REQ-XPL-002 記錄 Android 不可行。

**3. 音訊的解讀（review 注意事項 1）：** Media3 的 `MediaCodecAudioRenderer` 在本程序把 PCM 交給 `AudioTrack`，符合硬界線。這和 Linux 版音訊走 CDM `Decrypt` 再用 libav 解碼相同：解密後的音訊只留在本程序記憶體中。程式碼 review 要檢查：沒有 `AudioProcessor` 或其他攔截 PCM 的程式，沒有寫檔或送到其他程序。

**4. 安全等級（review 注意事項 2）：** 不主動用 `openSession(int)` 降到 L3。用裝置的預設等級。

**5. 其他平台的研究照原順序。** 下一個平台研究是 `X0-ios`。iOS 的 Safari 有網頁版，研究先查 Safari 的網頁用戶端能不能播放與用的 DRM（FairPlay）。

### lead 決定 62：X0-ios 結論的處理（研究的 L1、L2 與 SAMPLE-AES 的解讀）

背景：X0-ios（issue #97，PR #98 review PASS，head b6241c7）的結論：iPhone 預期不可行，iPad 要實測、有條件可行。Netflix 的串流是 fMP4，不是 HLS，所以 iOS 要用做法 A（本機產生 HLS 播放清單給 AVPlayer）或做法 B（`AVSampleBufferDisplayLayer`）。

**1. L1：iPad 不用 Mac 的 User-Agent。**
- iPad 的 Safari 預設送出 Mac 的 User-Agent。本專案的 App 不是 Safari，照抄這個字串就是宣稱 macOS，違反決定 56 與 REQ-XPL-025。
- User-Agent 只寫 iPadOS 的字串（「要求行動版網站」的格式）。T1-A 證實這個字串不能播放時，iPad 判定不可行。

**2. L2：做法 B 算決定 55 的受保護播放管線。**
- 條件：
  - 送入 `AVSampleBufferDisplayLayer` 與 `AVSampleBufferAudioRenderer` 的樣本是加密的，金鑰由 AVContentKeySession 交給系統。
  - 不用任何讀回畫面或 PCM 的 API。
- 理由：解密與解碼都在系統中，畫面與聲音不回到本程序。這和 Android 的 MediaCodec 輸出到 Surface 同類。
- 順序：X1 的探測任務先試做法 A。做法 A 失敗時才用做法 B。

**3. HLS `SAMPLE-AES` 的解讀。**
- AGENTS.md「HLS `AES-128`、`SAMPLE-AES` 與 ClearKey 也算加密，判定不支援」限制的是播放器自己拿金鑰解密。
- 金鑰由平台 DRM 處理時（FairPlay 的 `skd://` 經 AVContentKeySession，或 Widevine 的 `KEYFORMAT` 經 CDM `DecryptAndDecodeFrame`），走決定 55 的 2 種路徑之一，不在這條限制內。REQ-DSN-022 的判定規則（`SAMPLE-AES` 加 Widevine `KEYFORMAT` 是 `cbcs`）也是這個意思。
- 請 coordinator 在 AGENTS.md 該行補上「播放器自己處理金鑰的」這個限定。

**4. T1-A、T1-P 由使用者在自己的裝置做**（照決定 61）。經 coordinator 向 lead 申請租約，只記畫面結果與 User-Agent 的種類，不記 cookie、token 的值。T1 之前不派 iOS 開發任務。

### lead 決定 63：X0-windows 結論的處理（研究 10.1 節 L1～L4）

背景：X0-windows（issue #99，PR #102 第 2 次 review PASS，head 798630a）的結論：
- 路徑 A（Widevine CDM）預期不可行。原因是沒有 VMP 簽章，本專案無法合法取得。
- 路徑 B（Media Foundation 加 PlayReady）要實測，有條件可行。
- 不上 Microsoft Store，直接安裝可行。
- 現有 Rust 程式可以整個編成 Windows 版。

**L1：** 已在 issue #99 決定，研究文件 2.1 節已寫入。內容：路徑 B 寫 Edge 與 Windows。HDR 與 4K 預設不宣告，要 lead 另外確認。

**L2：做法 C（WebView2 或 ECS 的 EME）不用。**
- 身分沒有問題（研究 1.4 節）。
- 不用的理由：播放器是瀏覽器引擎，Rust 核心不在播放管線中。這等於另做一個網頁殼，和全原生 player 的目標不同。
- license 伺服器拒絕路徑 B 時，Windows 判定不可行。

**L3：交叉編譯先用 `x86_64-pc-windows-gnu` 與 mingw。**
- 不需要使用者接受 MSVC 的授權條款。
- mingw 建置不了必要的元件（例如 Media Foundation 的介面）時，lead 再請使用者確認 `cargo-xwin` 的授權。

**L4：T3 由使用者在自己的 Windows 電腦執行。**
- T1、T3 都由使用者做，qa 依使用者交回的 log 寫報告。
- 會取 license 的項目經 coordinator 向 lead 申請租約（決定 61 的做法）。
- 使用者沒有 Windows 電腦時，研究保留，開發不派（plan.md 第 4 節第 6 點）。

**T1、T3 之前不派 Windows 的開發任務。**

**決定 61 補充（X0-androidtv，PR #104 PASS）：** Android TV 的結論跟著 Android 的 T1（身分相同，只有 Android 上的 Chrome）。T1-TV 由使用者在自己的電視做，照決定 61。Android 的 T1 證實不可行時，Android TV 一併判定不可行，T1-TV 不用做。介面用 Compose for TV。

### lead 決定 64：G6-SEEK-FIX2 的做法（依 TD-SEEK-LATENCY，PR #100 PASS）

研究結論（`docs/perf/seek.md`）：
- 超過 1000 ms 的主因 1：716 秒這類目標的第 1 張畫面（IDR）大。前段下載速率只有 0.26～0.47 MB/s，原因在伺服器端或網路路徑，換連線方式無法解決。
- 主因 2：CDN 的 TTFB 偶爾很長，本專案無法控制。
- 只有方案 A（跳轉後第 1 個片段用低碼率版本）能縮短主因 1。

**決定：採方案 A，加方案 C。先做 1 個驗證關卡。**

1. **關卡（第 1 步，不寫程式）：** 實測 480p 的前段速率。
   - 用 `tools/lowload.sh --max 4 -- tools/perf/conn-curl.sh`，量 3 個 fragment 開頭目標的 480p need2，各 5 次。
   - 依量到的速率算出 716 秒的估計值。估計值 ≤ 300 ms 時繼續。超過時停下，在 issue 回報數字，lead 重新決定。
2. **方案 A：** 跳轉後的第 1 個片段用低碼率的影片軌，之後回到原本的影片軌。
   - 低碼率軌和原本的軌必須同樣加密、走同一條路徑（CDM `DecryptAndDecodeFrame`）。不可以為了跳轉改用沒有加密或保護較低的串流（決定 54）。
   - 低碼率軌的金鑰不在 license 中（CDM 回報沒有金鑰）時，這部片不用方案 A，照原本的方式跳轉。log 印 1 行 `seek lowres=off reason=nokey`。這不算加密路徑失敗。
   - 低碼率軌的選法：同一部片中解析度最接近 480p 的軌。沒有時不用方案 A。
   - 公開測試內容加 Sintel 的 480p 軌，登錄在 `src/testcontent.rs`。
   - 回到原本的軌時，畫面不可以停頓或倒退，影音同步照現有的驗收條件。
3. **方案 C：** 跳轉時中斷舊世代的請求（讀取迴圈中檢查世代）。
4. **不做：** 方案 B（最多省 42 ms）、D（要 drain 解碼器，CDM 不一定支援）、E（影響影音同步）。
5. **Netflix：** 本任務不播 Netflix。Netflix 的 manifest 有沒有低碼率軌、license 是否涵蓋，由 qa 在 0.3.0 rc 實測時記錄。結果是 `lowres=off` 時，Netflix 的跳轉照舊。G6-SEEK 的判定以公開測試內容為準（pm 決定 REQ-PLAY-020 的固定上限時已說明）。

驗收照 backlog G6-SEEK-FIX2 列的 (1)～(5)，加上：
- 每次跳轉的 log 有 `lowres=on|off`。
- 第 1 個片段之後的畫面解析度回到 1080p，log 有切換的時間點。

**決定 61 補充 2（X0-firetv，PR #106 PASS）：** Fire TV 預期不可行，結論看 T1-FTV（使用者在自己的 Fire TV 用 Silk 開網頁版）。T1-FTV 證實 Silk 可以播放時，lead 再決定 App 的 User-Agent 能不能寫 `Silk/`（研究 2.2 節）。不能播放時不用決定。review 的 3 個小問題（6.2 節連接埠與開發人員選項、2.1 節來源改引 UAX）留到下次修訂這份文件時處理。

**決定 63 補充（X0-tizen，PR #109 PASS）：** Tizen 與 webOS 可以用路徑 C（EME 加 MSE 加 `<video>`，核心編成 WASM）。和決定 63 L2 不衝突：Windows 有原生的受保護管線（路徑 B），所以不採用 WebView2；電視平台的 App 本身就是網頁技術，沒有其他原生管線可選。Tizen 預期不可行，結論看 T1-TZ（使用者在自己的 Samsung 電視用內建瀏覽器開網頁版）。T1-TZ 不能播放時不做 T2。

### lead 決定 65：X0-macos 結論的處理（研究 10.1 節 L1～L3）

背景：X0-macos（issue #110，PR #111 review PASS，head 938e0ec）的結論：
- 路徑 A（Widevine）預期不可行：沒有 VMP 簽章，和 Windows 相同。
- 路徑 B（AVContentKeySession 加 AVFoundation）要實測，有條件可行。
- 不經 Mac App Store 的安裝可行，開發者帳號不是必要條件。

**L1：路徑 B 的 User-Agent 照抄 macOS 上 Safari 實際送出的字串。**
- 這個字串在 Apple 晶片的 Mac 也寫 `Intel Mac OS X`。照抄的理由：作業系統是 macOS，瀏覽器家族是 Safari，都是實際值（決定 56）。
- 決定 62 L1 禁止的是在 iPad 用這個字串，那是宣稱另一個作業系統。
- HDR 與 4K 的 profiles 預設不宣告（同決定 63 L1）。

**L2：Apple SDK 只在 Apple 的硬體上使用。**
- 預設在使用者的 Mac 上建置與簽章（研究 5.5 節）。
- 要在 Linux 用 `MacOSX.sdk` 交叉編譯，必須由使用者確認接受 Apple SDK 的使用條款。lead 經 coordinator 詢問，使用者確認前不用。

**L3：最低版本 macOS 14.4**，可以用 `externalContentProtectionStatus`。

**補充（review 小問題 2）：** 讀回畫面的禁用清單加上 `AVSampleBufferVideoRenderer.copyDisplayedPixelBuffer`（REQ-XPL-021）。之後的程式碼 review 要檢查。iOS 的做法 B 同樣適用。

**T1（使用者在自己的 Mac 做）之前不派 macOS 的開發任務。**

**決定 65 補充（使用者回覆 L2，2026-12-14）：** macOS 與 iOS 都在 Linux 上用 xtool 的 Darwin SDK 建置。使用者接受 Apple SDK 的使用條款（coordinator 轉達）。

lead 查到的現況（只讀檔案，沒有建置）：
- xtool 的 SDK 套件 `~/.swiftpm/swift-sdks/darwin.artifactbundle` 含 `MacOSX.sdk`、`iPhoneOS.sdk`、`iPhoneSimulator.sdk`。
- `swift-sdk.json` 的 target triple 有 `arm64-apple-macosx` 與 `x86_64-apple-macosx`。
- 連結器是 `toolset/bin/ld64.lld`。
- 所以 SDK 與連結器都有 macOS 目標。還不確定的是：xtool 指令本身能不能打包 macOS 的 `.app`，以及 Rust 的 `aarch64-apple-darwin` 能不能用這套 SDK 與 `ld64.lld` 連結。

**新任務 X1-macos-buildprobe（研究，不需要 Mac，不播放）：**
1. 用這套 SDK 與 `ld64.lld`，把 1 個最小的 Rust 程式編成 `aarch64-apple-darwin`。程式經 `objc2` 連結 AVFoundation。
2. 確認 xtool 能不能打包 macOS 的 `.app`。不能時，寫出手動組 `.app` 的步驟（`Info.plist`、目錄結構）。
3. 用 `rcodesign` 做 ad-hoc 簽章，確認簽章結構正確（`rcodesign verify`）。
4. 不在 Mac 上執行。能不能啟動，等使用者有 Mac 時再測。
5. 結果補進 `docs/platforms/macos/research.md` 的 5.5 節，並寫進本決定紀錄。

排在下一個空出的 swe 名額，先於 X0-roku。它和 T1 無關，T1 之前也可以做。

**決定 61～65 補充（使用者決定「不可行的部分，無限延期」，2026-12-14）：**
- 預期不可行的平台與路徑不再請使用者實測，pm 標成「無限延期」：Android、Android TV／Google TV、Fire TV、Tizen、iPhone、Windows 路徑 A、macOS 路徑 A。決定 61～63 中的 T1、T1-TV、T1-FTV、T1-TZ、T1-P 取消。
- 保留要實測的項目：iPad（T1-A）、Windows 路徑 B、macOS 路徑 B、Disney+ 的 T1、T2、T4。
- 之後 webOS、Roku、tvOS 的研究判定預期不可行時，直接無限延期，不排實測。
- 研究名額的順序：X0-webos（進行中）→ X0-roku → X0-tvos → X1-macos-buildprobe。尚未研究的平台優先，所以 buildprobe 改排在最後（取代決定 65 補充的排序）。

**決定 65 補充 2（X1-macos-buildprobe 結果與使用者沒有 Mac，2026-12-14）：**

X1-macos-buildprobe（issue #118，PR #119 review PASS，head 2e17acd）的結果：
- Rust 的 `aarch64-apple-darwin` 用 xtool 的 `MacOSX.sdk` 與 `ld64.lld` 可以連結。產出 `Mach-O 64-bit arm64 executable`，連結 `AVFoundation.framework`。
- xtool 不能打包 macOS 的 `.app`。來源：xtool `Planner.swift` 334–345 與 `Packer.swift` 376–394（commit `5ecb327`）。改用手動組 `.app`，步驟在 `docs/platforms/macos/research.md` 5.5 節。
- `rcodesign verify` 對 `.app` 一定失敗。這是工具的限制（apple-codesign 0.29.0 `src/cli/mod.rs` 1797–1803），不是簽章的問題。

lead 決定：
- 接受替代的簽章檢查：`rcodesign verify` 只能輸出 PR 列出的 3 行已知訊息，並比對 Info.plist 與 CodeResources 的雜湊。
- 一行試播改成 `tools/macos/build-probe.sh`，結束碼 0 就是通過。qa 不用 `rcodesign verify Probe.app` 判定。
- PR #119 在 PR #111 之後合併，兩個都等 0.3.0 切線。

使用者回覆（coordinator 轉達）：使用者沒有 Mac。
- macOS 路徑 B 的 T1 與 `.app` 的啟動測試改成無限延期，等使用者有 Mac 才做。處理方式和預期不可行的項目相同。
- macOS 不再派開發任務。
- 保留要實測的項目改成：iPad（T1-A）、Windows 路徑 B、Disney+ 的 T1、T2、T4。

### lead 決定 66：YouTube 排第 1 與 R-youtube 的研究範圍

背景：使用者決定「把 yt player 加入，排前面」（coordinator 轉達，2026-12-14），取代「YouTube 排最後」。pm 已登錄 R-youtube（a3b8d17），sa 把 REQ-CLR 的里程碑暫定改成 YouTube 一般影片（4000172）。

**Y1：派工順序。** 下一個空出的 swe 名額派 R-youtube（swe-74）。`docs/multiservice/plan.md` 第 10 節同步改成 YouTube 排第 1。一次最多 1 個研究任務的規則不變。

**Y2：研究範本。** `research-template.md` 要等 D0 合併後才寫。R-youtube 先用 plan.md 第 3 節的 9 個問題，加上本決定 Y3 的項目。D0 的文件在分支 `D0` 的 `docs/disney/research.md`，可以當格式參考。

**Y3：YouTube 特有的風險，研究要先回答。**
1. 身分：只用網頁用戶端（Linux 上的 Chrome）的身分。不可以用 Android、iOS、電視或其他 App 的用戶端身分（innertube 的 client name、version、API key）。只有其他用戶端身分才能播時，判定不可行（決定 56、REQ-XPL-025）。
2. 網頁用戶端的證明機制：播放是否需要 PO token、BotGuard 或類似的證明。如果需要，寫出取得方式與它要執行什麼程式。研究不決定能不能用，由 lead 依結果決定。不可以偽造或重放別人的 token。
3. 播放清單與網址：串流網址的取得方式（signature、`n` 參數、SABR）。如果這些要執行服務的 JavaScript，寫出要執行的範圍。研究不決定能不能用，由 lead 依結果決定。
4. 加密狀態：一般影片、租借影片、Premium 各自有沒有加密，以及判斷方式（manifest 與分段的訊號）。有 1 個加密訊號，就走 CDM `DecryptAndDecodeFrame`（決定 54）。
5. 廣告：YouTube 的廣告是用戶端插入還是伺服器插入。不可以跳過或封鎖廣告。用戶端插入時，寫出播放器要怎麼照原樣播放。
6. 使用條款：服務對非官方用戶端的條款。只寫事實與來源，由使用者判斷。

**Y4：界線。** 只讀公開資料與開源程式（例如 yt-dlp、NewPipe、Invidious 的原始碼）。不送請求到 YouTube，不登入，不播放。參考實作用了其他用戶端身分或繞過的做法時，只記錄，不採用。

### lead 決定 67：release 附檔名稱改成 omniplay（v0.3.0 起）

背景：v0.3.0-rc.1 的附檔名稱是 `netflix-player-v0.3.0-rc.1-x86_64-linux.tar.gz`。產品與 repo 已改名 omniplay（決定 58）。名稱裡有服務名稱，也不符合「介面不放服務品牌」的規則。coordinator 轉達，要在 rc.2 或正式版前改。決定 58 原本把附檔名稱排在 TD-ONEBIN-TOOLS（0.4.0），本決定提前到 v0.3.0。

**決定：**
- 附檔名稱改成 `omniplay-<tag>-x86_64-linux.tar.gz`。例如 `omniplay-v0.3.0-x86_64-linux.tar.gz`。
- 只改名稱。附檔的內容不變：v0.3.0 仍是 `nfview` 與 `nfplay` 2 個執行檔。執行檔改名照決定 58，在 TD-ONEBIN-TOOLS 做。
- 由 platform 改 `tools/release.py`：`tarball()` 的檔名，與第 2 行 docstring 的 `netflix-player`。有提到舊附檔名稱的文件一起改。歷史紀錄（`docs/qa/`、`docs/test-reports/`、已發布版本的報告）不改。
- 在主 tree 的 main 上改。`release.py` 從主 tree 執行，所以 v0.3.0 的下一個 rc 與 promote 都會用新名稱。promote 會從 rc 的安裝目錄重新打包，所以只有 rc.1 也可以 promote，正式版的附檔仍是新名稱。
- 已發布的 `v0.3.0-rc.1` 附檔不改。

**驗證：** platform 改完後，`python3 -I tools/release.py status` 正常結束，`rg -n 'netflix-player' tools/` 沒有結果。下一次 rc 或 promote 的 release 頁面附檔名稱是 `omniplay-` 開頭。

### lead 決定 68：R-youtube 結論的處理（研究第 12 節 L1～L5）

背景：R-youtube（issue #120，PR #121 第 2 次 review PASS，head 59ce4a0）的結論：
- 網頁身分（`WEB` 用戶端加 Linux 上的 Chrome）可以取得一般影片，只有 SABR 串流。
- 一般影片沒有加密。租借影片用 Widevine，模式與編碼不明。
- 一般影片要 BotGuard 產生的 PO token。Premium 的影音可能不要，這點不確定（T13）。字幕一律要 PO token。
- 串流網址要執行 `base.js` 的 `n` 與 signature 函式。
- 免費帳號有用戶端插入與伺服器插入的廣告。

**L2：同意執行 `base.js` 的 `n` 與 signature 函式（選項 A）。**
- 理由：這是網頁用戶端的公開協定的一部分，網頁播放器也執行同一段程式（決定 56 的範圍）。它和內容金鑰、加密無關。
- 條件：
  1. 只在沙箱的 JavaScript 引擎內執行，例如 `rquickjs`。引擎沒有檔案、網路、行程與計時器以外的系統權限。
  2. 只執行抽出的 `n` 與 signature 函式和它們相依的程式，不執行整個 `base.js`。
  3. 每次執行有時間與記憶體上限。超過上限時播放失敗，畫面提示「服務協定改變」。
  4. `base.js` 不放進 repo。測試用的副本存在 `~/.cache/omniplay/`。
- 所以 REQ-CLR-001～007 的第 1 個里程碑維持 YouTube 一般影片（sa 4000172 的暫定），條件見 L1。

**L1：不執行 BotGuard（選項 A）。第 1 版只支援 Premium，不顯示字幕。前提是 T13 成立。**
- 理由：選項 B 用內嵌 WebKit 執行 BotGuard，但請求的 User-Agent 寫 Chrome。BotGuard 看到的瀏覽器家族和 User-Agent 不同，違反決定 56「User-Agent 寫實際的瀏覽器家族」。不採用這個組合。
- 研究 1.2 節的 JSDOM 加空 canvas 函式是回報不實的環境資料，不採用。
- T13 不成立（Premium 也要 PO token）時，YouTube 暫停，REQ-CLR 的里程碑改回 Tubi（pm 決定）。之後若要重新考慮 BotGuard，只能用同一個瀏覽器引擎的實際身分，例如內嵌 WebKitGTK 並送它實際的 User-Agent。這要另開研究，由 lead 另外決定。

**L3：第 1 版只支援 Premium 帳號（選項 A）。**
- 免費帳號在選片畫面與播放時顯示「不支援：需要 Premium」。不播放、不跳過、不封鎖任何廣告。
- 做法和 D1 只支援無廣告方案相同（決定 59）。

**L4：相依套件。**
- 同意：protobuf（`prost`）、JavaScript 沙箱（`rquickjs`）。版本在派工時由 swe 在 PR 列出，lead 確認。
- WebM 解封裝用現有的 libav，不新增套件。

**L5：接受協定維護的成本。**
- SABR、UMP 與 `base.js` 的程式集中在 YouTube 的模組，不散到 engine。
- 協定解析失敗時，log 寫出失敗的欄位，畫面提示「服務協定改變」。不改用其他用戶端身分或其他串流。

**租借影片：** 不在第 1 版。T5～T7 之後再判斷。CDM 目前只接 H.264（`src/cdm.rs:382`）。租借如果只有 VP9 或 AV1，要另開 CDM 的任務。

**使用者要決定與實測的項目（經 coordinator）：**
1. 使用條款（研究 1.6 節）：條款限制自動化存取、規避保護與反向工程。使用者判斷是否接受這個風險，以及服務可能停用帳號的風險。使用者同意前不派 YouTube 的開發任務。
2. 使用者有沒有 Premium 帳號。沒有時，第 1 版沒有可測的帳號，YouTube 暫停。
3. 實測（qa 執行，帳號操作由使用者）：T1、T3、T8、T9、T13。T13 要等 L2 的沙箱程式完成。T4～T7、T10～T12 之後再排。

**開發任務（使用者同意第 1 項後派）：**
- Y-SABR：SABR 請求與 UMP 回應的解析。用合成資料做單元測試，不連服務。
- Y-JSC：`base.js` 的 `n` 與 signature 函式抽取，在 `rquickjs` 沙箱執行。
- Y-PLAY、Y-CATALOG、Y-LOGIN：等 T1、T3、T13 的結果，再由 lead 拆分。

### lead 決定 69：研究 PR 不列進版本，用 `--force` 合併

背景：0.3.0 切線後，`issue.py merge` 在 PR #96 擋下 platform 的合併。理由是 X0-*、X1-*、R-* 不是 0.4.0 的目標任務（platform 在 issue #95 回報）。

**決定：**
- 研究任務不列進任何版本的目標任務。它們只有文件，不影響執行檔。
- platform 用 `--force` 合併這 12 個 PR：#96、#98、#102、#104、#106、#109、#111、#113、#115、#117、#119、#121。順序照 platform 的佇列，#119 在 #111 之後。
- `--force` 只用在只改 `docs/` 的 PR。#119 另有 `tools/macos/`，它不在 build 與 release 的範圍內，所以同樣適用。
- 之後的研究 PR 照這個規則，不用再問 lead。

**PR #84（DEF-RELEASE-LOG）：** 不用 `--force`。它改 `src/browse.rs` 等 5 個檔案，會改變 log，是 0.4.0 的修正。請 pm 把 DEF-RELEASE-LOG 加進 `docs/releases/next.md` 的 0.4.0 目標任務。之後 platform 照常合併，排在 TD-MULTISRC（#122）合併之前，以免和它的 `src/browse.rs` 衝突。

**決定 69 補充（pm b8647a5）：** pm 把 12 個研究任務加進 0.4.0 的目標任務。版本範圍由 pm 決定，所以照 pm 的做法：platform 照常合併，不用 `--force`。決定 69 的 `--force` 規則取消。之後的研究任務由 pm 在 review PASS 時加進當時的下一版。PR #84（DEF-RELEASE-LOG）還要 pm 加進 0.4.0 的目標任務。

**決定 69 補充 2（定案，pm 9944dbe）：** pm 撤回 b8647a5，研究任務移出 0.4.0 的目標任務，DEF-RELEASE-LOG 加進 0.4.0。所以回到決定 69 的原文：研究 PR 不列進版本，platform 用 `--force` 合併。上一則補充取消。PR #84 照常合併，不用 `--force`。

**決定 59 補充 3（D0 qa 觀察，`docs/qa/D0.md`，2026-12-14）：**

觀察 2：音訊的解密路徑。lead 確認 Disney+ 沿用現有做法：音訊用 CDM `Decrypt` 解密，再用 libav 解碼。
- 依據 1：AGENTS.md 禁止的例子是「CDM 的影片只解密路徑」。同一份硬界線另外寫「解密後的音訊只留在本程序記憶體中」，所以音訊的解密在程序內是允許的。
- 依據 2：決定 61 補充（Android 音訊）已用同一個解讀：解密後的音訊只留在本程序記憶體中，不寫檔，不送到其他程序。
- 這個解讀適用所有服務，不只 Disney+。研究文件第 266 行的寫法正確，不用改。
- 影片仍只走 `DecryptAndDecodeFrame`。D1-PLAY 的 review 要檢查：音訊 PCM 沒有寫檔、沒有送到其他程序。影片沒有呼叫 `Decrypt`。

觀察 3：T1 與 T9 會連到 Disney+ 的網域。
- T1：照決定 59，由使用者在自己的 Chrome 做（和 T2、T4 一起），經 coordinator 安排。
- T9：要 D1-CATALOG 完成後才能做，由 qa 用 Disney+ 的租約（M4）執行，lead 到時候排程。

觀察 1：「有條件可行」的結論寫法符合 plan.md 第 3 節，不用改。

### lead 決定 70：REQ-BRW-062 的 PSS 超過 300 MiB（v0.3.0-rc.1）

背景：qa 在 v0.3.0-rc.1 量到 browse 播放的 PSS 327 MiB，單獨 `test-play` 是 325～326 MiB，上限是 300 MiB。CPU 27.1% 符合。TD-PSS-BUDGET（`docs/perf/memory.md`）在 main 量到相同的值（324～333 MiB），所以這不是 0.3.0 新產生的問題。

**技術判斷：**
- 超過的主因是 GPU 驅動的 mapping，不是播放器的資料。這台機器有 2 張 GPU。wgpu 目前載入 GL 後端（約 16 MiB）與 NVIDIA 的 Vulkan 驅動（約 79 MiB），畫面其實用的是 radeon。
- 只用 Vulkan 並只載入 radeon 驅動時，量測值是 237、238 MiB，最差情況的上限是 257～259 MiB，都低於 300 MiB（`docs/perf/memory.md` 第 5、7 節）。
- 畫面佇列減到 4 張只省 9 MiB，會增加掉格的風險。不做。

**修正任務 TD-PSS-VULKAN：**
1. wgpu 只用 Vulkan 後端。沒有可用的 Vulkan adapter 時，才改用 GL，log 寫 1 行原因。
2. 程式啟動時，在建立任何執行緒之前，選出要載入的 Vulkan 驅動：
   - 使用者已設定 `VK_ICD_FILENAMES`、`VK_DRIVER_FILES` 或 `VK_LOADER_DRIVERS_SELECT` 時，不改任何設定。
   - 沒有設定時，從 `/sys/class/drm/card*/device/boot_vga` 找出負責顯示的 GPU，依它的 vendor id 選出驅動，設定 `VK_LOADER_DRIVERS_SELECT`。
   - 找不到、或選了之後沒有可用的 adapter 時，清除這個設定，改載入全部驅動。
   - log 寫 1 行 `gpu drivers=<選到的驅動|all> reason=<原因>`。
3. 用 Sintel 的 `test-play` 與 `browse --fake` 驗收：
   - `tools/measure.sh` 經 `tools/lowload.sh` 量 2 次，avg PSS ≤ 300 MiB，avg CPU ≤ 40%。
   - `tools/regress.sh` 和 main 比較全部 PASS，REQ-PLAY-103 與同步誤差不變。
   - 只設 `VK_LOADER_DRIVERS_SELECT` 為不存在的驅動時，程式改載入全部驅動，仍可播放。

**版本：** 版本由 pm 決定。lead 的建議：0.3.0 不等這個修正，REQ-BRW-062 記成已知的差距，附上本決定。TD-PSS-VULKAN 先進 main，再 cherry-pick 到 `release/v0.3.0` 出 v0.3.1，並照決定 48 列進 0.4.0 的目標任務。

**決定 64 補充（PR #126 的 `93d7521`，2026-12-15）：** lead 同意保留 `93d7521`。
- 做法：跳轉目標離所在片段的結尾不到 1 秒時，下一個片段的請求和第 1 個片段同時送出，影片與音訊都適用。
- 理由：只有方案 A 加 C 時，716 秒的 `resume_ms` 是 1007 與 872 ms，1007 超標。加上這個 commit 後是 789 與 981 ms。它只改請求的順序，加密與解碼的路徑不變。
- review 要檢查 3 件事：
  - 同時送出的請求也受方案 C 的世代檢查控制，新的跳轉會放棄它。
  - 連線數上限不變。
  - 沒有跳轉時的路徑沒有改。

### lead 決定 71：沒有 Premium 帳號時的 YouTube（決定 68 補充）

背景：使用者回答決定 68 的 2 個問題（coordinator 轉達，2026-12-15）：
- 接受 YouTube 使用條款的風險，含服務可能停用帳號。
- 沒有 Premium 帳號。

所以決定 68 的第 1 版（只支援 Premium）沒有帳號可以測。使用者要求 YouTube 排第 1，所以不暫停，改研究免費帳號的做法。

**決定：**
1. 開研究任務 R-youtube-free，下一個空出的 swe 名額先派它。
2. 研究結論是「可行」或「有條件可行」之前，不派 Y-SABR、Y-JSC。理由：兩個任務只在 YouTube 整體可行時才有用。
3. REQ-CLR-001～007 的里程碑暫時維持 YouTube 一般影片。R-youtube-free 判定不可行時，改回 Tubi，由 pm 決定。
4. 改寫決定 68 的 L1。新規則：只在實際的瀏覽器引擎內執行 BotGuard，所有請求的身分和這個引擎一致。JSDOM、空的 canvas 函式等回報不實環境資料的做法仍然禁止。
5. 決定 68 的 L3 改寫：免費帳號要照原樣播放廣告，包含用戶端插入與伺服器插入。不跳過、不封鎖、不縮短任何廣告。

**R-youtube-free 的研究範圍：**
1. 引擎與身分：
   - 比較內嵌 WebKitGTK 與 CEF（Chromium）。
   - 寫出每個引擎實際的 User-Agent。innertube 與串流請求都用這個身分，不可以混用。
   - 這個身分在 YouTube 網頁版拿到什麼格式（SABR、HLS 或 DASH），用戶端名稱是什麼。
2. BotGuard：
   - 在這個引擎內不修改地執行，是否通過檢查。附公開的回報或原始碼。
   - PO token 怎麼從引擎傳回播放器。界線：只傳 token，不傳任何影音內容。
3. 程序與記憶體：
   - 引擎會另外啟動程序，例如 WebKitGTK 的 WebProcess。確認這不違反「解碼後的畫面只留在本程序」。條件是引擎不碰影音內容。
   - 引擎增加的記憶體。PSS 上限是 300 MiB（REQ-PLAY-101）。如果引擎只在取得 token 時啟動，寫出啟動時間與之後能不能關閉。
4. 廣告：
   - 用戶端插入的片頭與片中廣告：怎麼取得、怎麼播放、要回報哪些事件。
   - 伺服器插入（SSAP）：分段的順序與回報。
   - 沒有回報或回報錯誤時，服務的反應。
   - 和 Y-SABR、Y-PLAY 的工作量估計。
5. 字幕：有 PO token 後可以顯示字幕，寫出要做的事。
6. 要使用者用免費帳號實測的項目（T 編號）。

**研究的界線：** 照研究範本（`docs/multiservice/research-template.md`）。只讀公開資料，不送請求到 YouTube，不登入，不播放。研究期間不安裝引擎。

### lead 決定 72：R-youtube-free 結論的處理（研究第 7 節 L1～L7）

背景：R-youtube-free（issue #130，PR #131 第 2 次 review PASS，head 01879dd）判定免費帳號「有條件可行」，風險高：
- WebKitGTK 的實際 User-Agent 是 Linux 上的 Safari 字串。它拿到 SABR 或 HLS，沒有公開資料。
- BotGuard 在 WebKitGTK 內能不能通過，沒有開源的實作可以參考。
- 引擎在輔助程序執行，合計約 300 MiB 以上。
- 廣告的播放與回報要反向工程網頁播放器，約 5.5～10.5 週。

**L1：引擎用 WebKitGTK（選項 A）。** 理由：系統套件，各發行版都有，User-Agent 是它的實際值（決定 56）。CEF 要帶 150～200 MB 的檔案，發行版沒有套件。只有在 WebKitGTK 不能通過 BotGuard 時，才另外考慮 CEF。HLS 不是選引擎的理由。拿到 HLS 時，照決定 54 判斷加密，沒有加密才可以走 libav。

**L2：先用網頁自己的 `WebPoClient`（選項 A）。** 它最接近網頁本身的行為。A 不能用時，改用選項 B（實際網頁加 BG 的流程）。兩個都在實際的 YouTube 網頁內執行，環境資料是實際值。

**L3：輔助程序每次播放啟動 1 次，取得 token 後結束（選項 A）。** 播放器程序的 PSS 上限 300 MiB 不變，輔助程序不和解碼同時執行。輔助程序暫不另訂上限，T4 量到之後再決定。引擎設定 `enable-media` 為 false。

**L4：維持 `ureq`，只對齊 User-Agent 與 `INNERTUBE_CONTEXT`（選項 A）。** T2 出現 403 或身分不一致的錯誤時，再考慮 libsoup。影音資料一律不經過引擎。

**L5：廣告先不投入，等實測。** 廣告的工作量大、風險高，而且要先知道 BotGuard 能不能通過。順序：T1 證實 WebKitGTK 可以播放，T5、T6 確認廣告的種類與取得方式之後，lead 再決定 L5。不跳過、不封鎖、不縮短廣告的規則不變。

**L6：使用者貼上 cookie（選項 B）。** 正本在播放器的設定檔（權限 600），和 Netflix 的 `login` 相同。輔助程序啟動時，播放器經 stdin 把 cookie 交給引擎，引擎用不保存資料的 session。理由：Google 常拒絕在內嵌的瀏覽器元件登入 **[不確定]**，而且和現有的登入方式一致。log 只寫 cookie 的名稱與數量。

**L7：有 PO token 後顯示字幕。** 請 sa、pm 修改 REQ-YT-023。

**下一步：**
1. 使用者實測（經 coordinator，只用瀏覽器）：
   - T1 加長：在 GNOME Web（WebKitGTK）用免費帳號播放 1 部一般影片 5 分鐘。可以持續播放，就表示 BotGuard 在 WebKitGTK 內不修改地通過。同時記下 T1 原本的欄位。
   - T5、T6、T7：用 Chrome。
2. T1 通過後，lead 派 Y-JSC、Y-SABR，再派輔助程序的原型 Y-BGPROTO。T1 不通過時，lead 另外決定是否研究 CEF。
3. T5、T6 之後，lead 決定 L5。L5 選 B 時，免費帳號判定「不支援」，YouTube 暫停。

**決定 64 補充 2（G6-SEEK-FIX2 的 Netflix 回歸，`handoff/G6-SEEK-FIX2-qa.md`，2026-12-15）：**
- 2 次播放都有 `license released`，沒有 E123，`dropped` 最多 0.10%。方案 C 在 Netflix 沒有退步。
- Netflix 每次跳轉都是 `seek lowres=off reason=notrack`。原因：方案 A 的低解析度軌只有公開測試內容（`src/testcontent.rs`）提供，Netflix 的來源沒有提供。所以 Netflix 的跳轉延遲只有方案 C 的改善。
- 這符合 PR #126 的範圍。G6-SEEK-FIX2 依驗收判定，不因這一點 Redo。
- 新任務 G6-SEEK-NFLOW：Netflix 的來源提供低解析度軌。先查 3 件事，再實作：
  1. manifest 有沒有同一個影片的較低解析度軌，請求時要不要另外的 profile。送出的 manifest 參數照網頁用戶端，不宣告不同的裝置能力。
  2. 低解析度軌和 1080p 是否用不同的 key。如果要另外的 license，或 license 沒有它的 key，判定不做。不另外請求 license。
  3. CDM 從 480p 換到 1080p 時，解碼器要不要重新初始化。
- 另外一個已知行為：暫停中跳轉時，畫面停在 480p，繼續播放才回到 1080p。併進 G6-SEEK-NFLOW 一起處理。
- 版本由 pm 決定。

### lead 決定 73：播放器與選片畫面的流程參考 Netflix 網頁版（使用者需求，2026-12-15）

**範圍：** 只參考操作流程與互動。不用 Netflix 的名稱、標誌、配色、字型、圖示，也不模仿可辨識的整體外觀。REQ-BRW-072 不變。

**觀察的做法：**
1. 先用公開資料（官方說明中心的按鍵與操作說明）。不夠時才在網頁版觀察。
2. 網頁版觀察：lead 開 1 個獨立設定檔的 Chrome（`~/.cache/omniplay/nf-web/chrome/`），使用者登入。規則照 `handoff/CREDENTIALS.md`。
3. 網頁版播放會占 1 個播放名額。所以觀察播放畫面時，qa 先向 lead 申請 Netflix 租約，不和 omniplay 同時播放。只看首頁、詳細頁時不需要租約。
4. qa 觀察後寫成文字紀錄。內容：畫面的元件與位置（例如左上、底部）、按鍵、按下後到哪個畫面、出現的時間。sa 依這份紀錄寫需求。
5. 不把網頁版的截圖放進 repo，也不給其他角色。qa 截圖只用來自己看，報告完成後刪除。報告用文字或自己畫的線框圖（ASCII）。
6. 用 CDP 只讀取，不注入腳本。不送網頁本身不會送的請求。

**DEF-PLAY-BACK：** 照原計畫進 v0.3.1 hotfix，不等新的需求。sa 先確認 REQ-BRW-024 要不要把按鈕移到和網頁版流程相同的位置（例如播放畫面左上角）。sa 在 swe-83 開工前回覆。改位置只影響 `ui.rs` 的版面，工作量不變。

**排工：** `src/ui.rs` 是 1 個大檔。新需求有很多項會改播放畫面，多個 swe 同時改會衝突。lead 派工時把控制列、選單等拆成獨立的模組（例如 `src/player_bar.rs`），先建空檔再派。

**決定 59 補充 4（D0 帳號實測，`docs/qa/D0.md`「帳號實測」，2026-12-15）：**
- T1、T2、T4 都 PASS。網頁用戶端的情境是 `ctr-regular`，`METHOD=SAMPLE-AES-CTR`。D1 先做 `cenc`。`cbcs` 照 D1-HLS 的結果決定。
- 音訊有 `mp4a.40.2` 與 `ec-3`。主播放清單有 22 個 `EXT-X-DISCONTINUITY`。D1-HLS 已涵蓋這 2 點。
- 音訊分段沒有 `EXT-X-KEY`，可能沒有加密。處理方式：
  1. 每條軌各自判斷加密。有加密訊號的軌走 CDM `Decrypt` 加 libav（補充 3）。沒有加密訊號的音訊軌直接用 libav 解碼。
  2. 影片軌有加密訊號時，影片照舊只走 `DecryptAndDecodeFrame`。這條不變。
  3. 選音軌只依語言與格式的偏好。不因為某條軌沒有加密就選它。同語言、同格式有加密與不加密 2 種時，選加密的那條。
  4. D1-PLAY 加 1 個測試：加密與不加密的音軌並存時，選擇結果符合第 3 點。
- 實測用的設定檔 `~/.cache/omniplay/disney-test/chrome/` 保留，D1 的帳號實測再用。瀏覽器已關閉。
- 補充 4 和 AGENTS.md 第 99 行的字面不一致（pm 指出）。補充 3 的音訊路徑也一樣。lead 建議改第 99 行，已交 coordinator 問使用者。使用者同意前，D1 的 Disney+ 播放不實作不加密音訊的路徑。使用者不同意時，撤回補充 4，Disney+ 的 D1 暫停。
- 使用者已同意（2026-12-15）。coordinator 已改 AGENTS.md 第 99 行（ded006a）。補充 4 生效，D1-PLAY 照補充 4 實作。

**決定 72 補充（YouTube 帳號實測，`docs/qa/R-youtube-free.md`「帳號實測」，2026-12-15）：**
- T1 PASS：WebKitGTK 2.54.4 的 `User-Agent` 和研究 1.2 節相同。`clientName` 是 `WEB`，`browserName` 是 `Safari`，`osName` 是 `X11`。格式是 SABR（有 `serverAbrStreamingUrl`，沒有 `hlsManifestUrl`）。
- T1 只播了約 1 分鐘，不夠證明 BotGuard 通過（決定 72 要求 5 分鐘）。請使用者在 MiniBrowser 再播 1 部 5 分鐘，回報有沒有中斷或錯誤訊息。
- T5：5 部都是用戶端插入的廣告（`adPlacements`，`daiType` 空的），2 部有 `adSlots`。T6：片頭廣告期間沒有新的 `player` 請求，影音推定走同一個 SABR 連線。回報有 5 種路徑。
- T7：`timedtext` 有 `pot`，長度 116。
- qa 的 3 點偏差都接受：
  1. 第 5 部的廣告沒有看完。這是觀察提早結束，不是跳過廣告，不影響結論。
  2. 用 1 次只讀的 `Runtime.evaluate` 讀 `ytcfg`。只讀，符合規則。
  3. Chrome 載入的擴充功能是系統裝的 KDE Plasma 瀏覽器整合，只處理媒體控制，不擋廣告。之後的測試用 Chrome 加 `--disable-extensions`。
- **L5（暫定 A）：** 免費帳號的廣告在播放器內照原樣播放，回報照網頁用戶端送出。細節等 Y-SABR 查清廣告影音怎麼經 SABR 送來，再寫成 Y-ADS 研究。查出廣告無法照原樣播放時，改成 B：免費帳號判定「不支援」。
- 5 分鐘播放通過後，派 Y-JSC、Y-SABR，再派 Y-BGPROTO。swe 名額現在是滿的，排序由 pm 決定。
- 5 分鐘播放通過（使用者，2026-12-15）：MiniBrowser 播 1 部一般影片。從 0 秒連續播到 551 秒，只有 1 段播放區間，沒有中斷。`video.error` 是 null，掉格 14/16445。結論：BotGuard 在不修改的 WebKitGTK 內通過，L1～L3 維持。Y-JSC、Y-SABR、Y-BGPROTO 可以派，照 pm 排序（0.5.0）排在 0.4.0 的任務之後。

### lead 決定 74：UX-FLOW 的任務拆分（`docs/requirements/ux-flow.md`，sa 66b91cf）

| 任務 | REQ | 內容 | 前提 |
|---|---|---|---|
| DEF-PLAY-BACK | REQ-BRW-024 | 播放畫面左上角的返回按鈕。走 v0.3.1 hotfix | 已派（#137） |
| TD-UI-PLAYER-SPLIT | 無（行為不變） | 把 `src/ui.rs` 的控制列與選單搬到 `src/player_bar.rs`、`src/player_menu.rs`。讓之後的任務分開改檔 | DEF-PLAY-BACK、D1-HLS 合併後 |
| UX-BAR | REQ-UX-020、021、022、024 | 控制列的片名與集名、前後 10 秒、視窗模式也自動隱藏、音軌與字幕合成 1 個面板 | TD-UI-PLAYER-SPLIT |
| UX-NEXT | REQ-UX-023、031、032、033 | 選集面板、下一集按鈕與倒數、連續播放的確認。片尾位置用現有的 `creditsOffset` | TD-UI-PLAYER-SPLIT、TD-MULTISRC |
| UX-DETAILS | REQ-UX-010、011、013 | 詳細頁開在首頁上方、播放鍵的文字、選集的內容 | TD-MULTISRC |
| UX-CARD | REQ-UX-004、006 | 展開卡片、繼續觀看直接播放 | UX-DETAILS |
| UX-HOME | REQ-UX-001、002、003、005 | 主打區、頂端列、排的箭頭、排名數字 | TD-MULTISRC |
| R-UXDATA | REQ-UX-007、012、030、034 的資料 | 研究片頭位置、我的清單（讀與寫）、演員與類似內容、片尾推薦的資料來源。只用網頁用戶端本身送的請求 | qa 的網頁版觀察 |
| UX-SKIP、UX-MYLIST、UX-POSTPLAY | REQ-UX-030、007、034（012 的類似內容併入 UX-DETAILS 的後續） | 依 R-UXDATA 的結論 | R-UXDATA |
| UX-SPEED | REQ-UX-025 | 播放速度。聲音用 libavfilter 的 `atempo` 保持音高，影片依時鐘調整。改到音訊管線與同步 | 獨立 |
| （P2） | REQ-UX-040 | 設定檔選單照 pm 決定併入 P2 | P2 |

- REQ-UX-050、051 套用到每個任務。每個任務的驗收都附截圖與只用按鍵的腳本。
- 資料一律經 TD-MULTISRC 的 `Source` 取得，不在畫面的程式直接呼叫服務的 API。服務沒有某項資料時，畫面不顯示對應的區塊（REQ-UX-001、012、030、034 都有這條）。
- `src/browse.rs` 也是大檔。UX-DETAILS、UX-CARD、UX-HOME 同時派時，lead 先把首頁與詳細頁拆成獨立的模組再派。
- 網頁版觀察：lead 已開 Netflix 用的 Chrome（`~/.cache/omniplay/nf-web/chrome/`，CDP 9336），等使用者登入。觀察項目：sa 的 3 個待觀察值、R-UXDATA 要的請求路徑與欄位名稱。觀察播放畫面時 qa 先申請 Netflix 租約。
- 版本與順序由 pm 決定（KICKOFF-pm 的排序原則）。

### lead 決定 75：真的登入資料目錄已搬移（qa 在 TD-ONEBIN-TOOLS 發現，2026-12-15）

**來源：** swe-82（D1-HLS）在 02:35:44 執行 `tools/regress.sh --bin <main 的 build>`，產生 regress 基準。這個指令沒有設暫時的 `HOME`，`tools/regress.sh` 本身也不設。這個執行檔含 ac541f1 的搬移程式，所以在 02:35:45 搬移了真的目錄。lead 從各 agent 的指令紀錄查到這個時間點。

**判斷：** 接受這次搬移，不還原。

- 搬移的結果正確：`~/.config/nfplay` 連到 `~/.config/omniplay/netflix`，`~/.local/share/nfplay` 連到 `~/.local/share/omniplay`。qa 沒有讀內容。
- 決定 58 本來就要在 0.4.0 rc 搬移，只是提早了。舊的 v0.3.x 執行檔經連結讀同一份資料，不受影響。
- 還原要移動登入資料的目錄，風險比保留高。

**之後：**

- 真的目錄的搬移已經完成。「main 的 build 只用暫時的 `HOME`」這條限制取消。0.4.0 rc 不再需要搬移的步驟，qa 實測 rc 時確認舊路徑仍是連結就好。
- 開發測試仍照舊用暫時的 `HOME` 與 `XDG_*`，避免動到真的登入資料（AGENTS.md 硬界線）。
- `tools/regress.sh` 不改。

### lead 決定 76：REQ-PLAY-086、087 交給 lead 的 3 處（sa 02906dc）

**1. REQ-PLAY-086 的格式錯誤：回報錯誤，不自動取出 field 2。**

- `Cdm::set_server_certificate` 送進 CDM 前檢查輸入。第 1 個 byte 不是 `0x0a`（`SignedDrmCertificate` 的 field 1）時，回報錯誤，不呼叫 CDM。
- 錯誤訊息寫輸入的種類與位元組數，例如 `service certificate format: SignedMessage type 5, 714 bytes (need field 2)`。不寫內容。
- 理由：解析服務回應是呼叫端的工作（`src/testcontent.rs` 已經取出 field 2）。CDM 層只擋格式，不猜意圖。自動取出會把呼叫端的錯誤藏起來。
- 時限：4 個函式都要有 10 秒上限，CDM 的呼叫本身不回來時也一樣。做法由 swe 提出，review 確認。逾時後這個 CDM 實例不再使用，播放器回報 `CDM timeout`。

**2. REQ-PLAY-086 驗收 (2) 的開發用變數：`NFVIEW_HLS_RAW_CERT=1`。**

- 只有 `test-hls` 讀這個變數。設了之後，`HlsLicense` 把伺服器回應的整包 `SignedMessage` 交給 `set_server_certificate`。
- 依上面第 1 點，結果是格式錯誤，不呼叫 CDM。驗收 (2) 的「格式錯誤或 `CDM timeout`」取前者。CDM 不回來的情況由驗收 (1) 的假 CDM 測試。
- 變數名稱用 `NFVIEW_` 字首，和其他開發用變數相同（決定 58）。

**3. REQ-PLAY-087 驗收 (4) 讓 `play --fake` 失敗：`NFVIEW_FAKE_E123=99`。**

- 現有的變數，`play --fake` 已經支援（G7-RETRY）。前 99 次授權請求都回傳 E123，畫面停在 E123 訊息，等使用者關閉。不用新增程式。
- 驗收 (2) 有 `test-*` 指令不支援 `NFVIEW_INJECT_DECODE_ERR` 時：swe 把同一個變數接到該指令，不新增其他變數。

**派工順序：**

- DEF-CDM-CERT-BLOCK（0.4.0）改 `src/cdm.rs` 與 `src/testcontent.rs`。D1-HLS 也改 `src/testcontent.rs`，所以等 D1-HLS 合併後再派。名額順序排在 D1-LOGIN 之後、D1-CATALOG 之前。D1-PLAY 等它合併。
- DEF-TEST-EXIT（0.5.0）照 pm 的順序，有空的名額再派。

### lead 決定 77：DEF-CDM-PRIVACY 的處理（triage `docs/triage/DEF-CDM-PRIVACY.md`）

**根因：** Axinom 的 cbcs license 讓 CDM 在資料目錄寫出 `common`。之後同一個目錄的 CDM 都進入 privacy mode，先要 service certificate。測試內容的 license 程式沒有處理，所以拿不到金鑰。真實目錄 `~/.local/share/omniplay/cdm/common` 在 02:42:42 出現（swe-82 的 D1-HLS 實測）。Netflix 路徑先設定 service certificate，不受影響。

**1. 程式修正：併進 D1-HLS（swe-82），不另開任務。**

- D1-HLS 已經有核心修正（`HlsLicense`），也是讓 `common` 出現的任務。
- Scope 加：`src/testcontent.rs` 新增共用函式（triage 建議的 `license_with_proxy`），`license_for`、`license`、`HlsLicense` 都呼叫它。`update` 後沒有 usable 金鑰時回傳錯誤。
- Scope 加：`src/bin/nfpoc.rs`、`src/bench.rs` 只改成呼叫共用函式。
- `src/cdm.rs` 不改。`license_challenge` 辨識 `08 04` 的部分併入 DEF-CDM-CERT-BLOCK（它本來就改 `cdm.rs`）。
- 驗收：triage 報告第 3.1 節的驗收 1～4。
- DEF-CDM-PRIVACY 在 D1-HLS 合併時一起關閉。

**2. 真實目錄的 `common`：刪除。**

- 檔案是測試內容產生的，不是使用者的資料。02:42 前沒有這個檔，Netflix 照常播放。刪除後回到 02:42 前的狀態（triage 情況 D）。
- 權限設定擋下 lead 的刪除指令，交 coordinator 問使用者。刪除前確認沒有播放器在執行。
- 刪除前，用真實目錄跑的 regress 與量測，結果都不採用。

**3. 修正合併前的限制：** 所有 swe 跑測試內容時，`XDG_DATA_HOME` 用暫時目錄。swe-82 跑 Axinom（`test-hls cbcs`）時一定用暫時目錄。

**4. SIGINT：**

- `tools/headless.sh` 第 79 行加 `env --default-signal=INT,QUIT`（triage 3.2 第 1 點）。headless.sh 由 coordinator 維護，交 coordinator。
- 用 `&` 啟動 `headless.sh` 的 script，要停止播放時送 SIGTERM（swe-77 的 `pss_breakdown.sh`）。
- `test-*` 失敗後不結束的部分由 DEF-TEST-EXIT 處理。

**決定 77 補充（DEF-CDM-CERT-BLOCK，issue #143）：** 測試內容遇到 privacy mode 時，改用 EME 標準流程。把伺服器回應整包交給同一個 session 的 `update`。CDM 會在同一個 session 送出 license 請求。不再用 `set_server_certificate` 加新 session。原因：swe-86 實測，Widevine CDM 不完成「還在等 service certificate 的 session」的 `CloseSession`，關閉一定逾時。`set_server_certificate` 保留給 Netflix 使用。

**決定 77 補充 2（使用者規定，2026-12-15）：** coordinator 不寫、不改程式碼，`tools/` 的腳本也一樣（AGENTS.md 第 13 行）。之後 `tools/` 的修改由 lead 開 issue 派給 swe，出版與合併用的工具交給 platform。e85d283（headless.sh 逾時）與 4aa6a5e（SIGINT）已在 main，triage 與 coordinator 都驗證過，lead 不另外補 review。之後有問題時照一般流程派工。

### lead 決定 78：Disney+ 從瀏覽器帶入登入（使用者提議，2026-12-15）

背景：DEF-DSN-LOGIN（issue #156）的密碼登入實測 4 次都回 `bad-credentials`。使用者在網頁版用同一組密碼可以登入。使用者提議：先在 Chrome 登入，再把登入後的資料交給 omniplay。

決定：做。和 #156 並行，不取代。

1. 帶入的值：網頁版 SDK 的 refresh token。只帶這 1 個。access token 由 omniplay 用 refresh token 換新。不帶 cookie（網頁版的 API 請求不送 cookie，triage 報告 7.6 節）。
2. 存放位置與欄位：由 triage 從公開 JS 查出網頁版存 token 的 localStorage 鍵與欄位。triage 不用帳號，不讀使用者瀏覽器的資料。
3. 交給 omniplay 的方式：比照 `omniplay login netflix`。使用者自己在 Chrome DevTools 複製值，在終端機貼上。新增 `omniplay login disney --from-browser`。輸入不顯示。程式立刻用 refresh token 換 1 次 token，成功才存檔（0600）。失敗時不存檔，顯示原因。
4. refresh：用 D1-LOGIN 現有的 refresh 流程。網頁版的 refresh token 換新後，瀏覽器裡的舊 token 可能失效，網頁版可能要重新登入。在 `docs/usage.md` 寫明。
5. 身分：refresh 的請求用網頁用戶端的 header 與 UA（決定 56）。帶入的是網頁版自己發的 token，不偽造身分。
6. 機密：任何角色都不讀、不印、不記錄 token 的值。值只由使用者輸入（AGENTS.md 硬界線）。
7. 和 #156 的關係：#156 第 2 段（swe-95）照做。2 條路都保留。密碼登入修好前，`docs/usage.md` 建議先用 `--from-browser`。
8. 風險：如果服務依傳輸層判斷（triage 7.6），服務也可能拒絕 refresh。實測時一起確認。

### lead 決定 79：`lowload=0` 的結果是否採用（qa 問題，2026-12-15 14:25）

背景：本機有 3 個使用者的 VM（`qemu-system-x86`）一直在使用 CPU。load average 在 5～7 之間。regress 與量測經 `tools/lowload.sh --max 4` 開始，執行中 load 升到 4.1～4.5，結果是 `lowload=0`。agent 不停止、不調整這些 VM。

決定：負載只會讓結果變差。所以在 `lowload=0` 時通過門檻的結果可以採用。沒有通過門檻的結果不能直接判定失敗，要在 `lowload=1` 時重跑。

1. regress：`lowload=0` 而且 `pass` 全部通過、`diff=0` 時採用。報告寫出 `lowload=0` 與 `load_max`。有 DIFF 或 FAIL 時，在 `lowload=1` 時重跑 1 次，用重跑的結果判定。
2. CPU、時間、同步誤差、跳轉時間的量測：`lowload=0` 而且符合門檻時採用，報告寫出 `lowload=0` 與 `load_max`。超過門檻時，在 `lowload=1` 時重跑，用重跑的結果判定。
3. PSS 與記憶體：負載不影響記憶體用量。`lowload=0` 時照常採用，報告寫出 `lowload=0` 與 `load_max`。
4. 改前與改後的比較（例如 TD-BAR-REDRAW 的 CPU 比較）：2 次量測的 `lowload` 要相同。不同時，在同樣的條件下重量。
5. 第 1、2 點要重跑時，等待 `lowload=1` 超過 2 小時就不再等待。用 `lowload=0` 的結果判定，報告寫出等待的時間與 `load_max`。

### lead 決定 80：`--from-browser` 改用網頁版 identity 的 token（issue #166，2026-12-15）

背景：triage 報告 `docs/triage/DEF-DSN-LOGIN.md` 8.7（731bf1b）。網頁版登入後，首頁把 token 換成 identity SDK 的 token，存在 localStorage 的 `DTCI-DISNEYPLUS.WEB-PROD.token`。使用者第 2 次實測（34f23e6）：用這個鍵的 `refresh_token` 送 BAM 的 `refreshToken`，回 `token.service.invalid.grant`。BAM 不接受 identity 的 refresh token。

1. 輸入改成 `DTCI-DISNEYPLUS.WEB-PROD.token` 的整個 JSON 值。這一點修改決定 78 的「只帶入 refresh token」與「`{` 開頭時拒絕」。
2. omniplay 只取 `access_token`、`refresh_token`、`expires_in`、`refresh_expires_in`、`access_token_type`、`region`。其他欄位（例如 `id_token`）不存、不印。`access_token_type` 不是 `Account` 時不送請求，判定「瀏覽器還沒有登入」。
3. 換新：`POST https://login.disney.com/token`，form 內容 `grant_type=refresh_token`、`client_id=DTCI-DISNEYPLUS.WEB`、`refresh_token`。header 有 `Authorization: Bearer <access token>` 與 `X-Disney-Identity-Operation: refreshToken`。不加裝置 token 的 header。User-Agent 照舊。這是網頁用戶端的公開協定，在決定 56 的範圍內。
4. 換新成功後，用新的 access token 送 1 次現有的帳號檢查請求（唯讀）。BAM 接受才存檔。存檔照 REQ-DSN-030（目錄 0700、檔案 0600），並記下來源 `identity`。
5. 來源是 `identity` 的登入資料，之後的換新都走第 3 點的請求：access token 到期前 60 秒內，或 BAM 回 401 時。密碼登入的登入資料照舊走 BAM。
6. 實測失敗時（例如 `/token` 要求裝置 token），只回報狀態碼與錯誤碼，lead 再決定。不偽造裝置資料。

### lead 決定 81：撤回決定 80（issue #166、#180，2026-12-15）

背景：使用者第 3 次實測 `--from-browser`（34f23e6）成功。貼上的值從 localStorage 複製（第 3 版步驟：`DTCI-DISNEYPLUS.WEB-PROD.token` 的 `refresh_token`）。BAM 的 `refreshToken` 接受 identity 的 refresh token。第 2 次的 `invalid_grant` 推定是 refresh token 已經輪替：複製之後，網頁版自己換新 1 次，舊值失效。

1. 撤回決定 80。輸入照決定 78：只貼 refresh token 的值，`{` 開頭時拒絕。換新照舊走 BAM。
2. D1-LOGIN-IDENTITY（issue #180）改成只改文件：`docs/usage.md` 2.1 節。
   - 複製的位置：localStorage 的 `DTCI-DISNEYPLUS.WEB-PROD.token`，欄位 `refresh_token`。Console 指令照第 3 版（回傳 `access_token_type`，是 `Account` 才貼上）。
   - 複製後馬上貼上。複製後不要重新整理或繼續使用網頁版，以免 token 輪替。
   - 貼上成功後關閉無痕視窗，不要按登出。
   - 失敗訊息有 `invalid_grant` 時，回網頁版重新整理，再複製 1 次。
3. sa 把 REQ-DSN-032、033 改回決定 78 的輸入格式，加上第 2 點的操作要求。

### lead 決定 82：Netflix 與 YouTube 各有專用的 swe（使用者要求，2026-12-15）

1. swe 上限仍是 4 個。4 個名額分成 4 條線：Netflix、YouTube、Disney+、多服務共用（選片畫面、搜尋、設定檔畫面）。
2. Netflix 線：目前是 swe-101（P1，設定檔的 catalog 與 MSL）。P1 完成後依序派 P2、G6-SEEK-NFLOW。
3. YouTube 線：派 Y-JSC（swe-107），之後依 pm 排序派 Y-SABR、Y-BGPROTO。YouTube 的任務版本仍是 0.5.0，不列進 0.4.0。0.4.0 切線前，platform 照規則等切線再合併。
4. Disney+ 線：目前是 swe-106（DEF-DSN-DEEPLINK），之後派 TD-DSN-PLAY-NITS、D1-PROFILE。
5. 多服務線：目前是 swe-104（M3），之後派 M2、M5、M6。
6. 某條線暫時沒有可派的任務時，名額先給其他線的下一個任務。那條線有任務時優先拿回名額。

### lead 決定 83：`--from-browser` 的複製位置改回 `__bam_sdk_access--` 鍵（issue #180，2026-12-15）

背景：使用者回答（coordinator 轉達）：第 3 次成功時，貼上的值來自 localStorage 的 `__bam_sdk_access--` 鍵，不是 `DTCI-DISNEYPLUS.WEB-PROD.token`，也不是 Network 分頁。決定 81 推定的來源是錯的。第 2 次用 `DTCI-DISNEYPLUS.WEB-PROD.token` 的 `refresh_token`，BAM 回 `token.service.invalid.grant`。所以 BAM 不接受 identity 的 refresh token，只接受 BAM SDK 的 refresh token。

1. 複製位置改成 localStorage 的 `__bam_sdk_access--disney-svod-3d9324fc_prod` 鍵，欄位 `context.refreshToken`（triage 報告 `docs/triage/DEF-DSN-LOGIN.md` 第 8 節）。貼上前確認 `context.accessTokenType` 是 `Account`。
2. Console 指令只回傳 `accessTokenType`，不在畫面顯示 token 的值。
3. 決定 81 的操作要求保留：複製後馬上貼上、不重新整理、不按登出、成功後關閉無痕視窗。`invalid_grant` 時回網頁版重新整理，再複製 1 次。
4. 程式不改。輸入照決定 78。
5. `docs/usage.md` 2.1 節與 REQ-DSN-032、033 的鍵名與欄位名要改。D1-LOGIN-IDENTITY 判 Redo，只改文件，派給 Disney+ 線的 swe。
6. 決定 80 仍然撤回。

### lead 決定 84：Y-ADS 研究的 L1～L4 與 T6（issue #199，PR #201，2026-12-15）

背景：Y-ADS 研究（PR #201，review PASS，head 22b1809）判定免費帳號的廣告「有條件可行」。研究第 8 節列出 4 個要 lead 決定的事項。

1. L1 略過按鈕：選 A。
   - 只在服務的回應有 `skipAdRenderer`，而且播放時間到達 `skipOffsetMilliseconds` 時，才顯示略過按鈕。
   - 只在使用者按下時略過，送服務的 `skip` 回報。不自動略過，不提前顯示。
   - 這是照服務的規則讓使用者選擇，不是播放器自己縮短。決定 71 第 5 點的「不跳過」指播放器自己跳過，意思不變。
   - sa 在 REQ-YT-022 加上這個規則。
2. L2 SSAP 的時間算法：選 A。Y-PLAY 照網頁播放器（BJS2）的 `timescale` 預設值與取整。Y-SABR 已經 review PASS，不退回。
3. L3 可見度回報：選 A。
   - 播放器自己量測，值只來自視窗的實際狀態（是否顯示、是否最小化、是否在前景、播放器區域的大小）。
   - 其他視窗遮住播放器或視窗最小化時，照實回報。不寫固定值，不寫「一直可見」。
   - 不執行 Google 與第三方的量測程式。
   - T4 證實服務不接受時，改成 C：判定不可行，L5 改 B。
4. L4 廣告影片的 PO token：T2 之後決定。
5. T6 的步驟照 review 的建議修改：
   - 只封鎖 2 個網址（`/instream/ad_status.js`、`/pagead/id`），不封鎖整個主機。
   - 判定方式加 1 條：`pings` 的請求都有送出。
   - 文件由 Y-PLAY 拆任務時一起修改。在那之前，qa 照本決定的步驟做 T6。

### lead 決定 85：swe 上限降為 2 個（使用者要求，2026-12-15）

1. swe 同時最多 2 個。決定 82 的 4 條線保留，排序照 pm 的 backlog，同一時間只有 2 條線有 swe。
2. 目前 4 個 swe 中，保留 2 個最接近合併的 0.4.0 任務：
   - swe-109：TD-DSN-PLAY-NITS（PR #204，只差合併 main 後的修正）。
   - swe-115：P2（PR #209，只差 F3）。
3. 暫停 2 個：
   - swe-117：M5（PR #208，要合併 main 並接上 `set_profile_id()`）。
   - swe-118：TD-DSN-KIDS（issue #207，剛開始）。
   - 做法：swe 停在可以 build 的狀態，commit 到自己的分支，不開新的 PR。
   - swe 在 issue 留言寫出進度與下一步，然後結束這一輪。lead 用 `tools/agent_close.py` 關 tab，worktree 與分支保留。
4. 恢復順序：有名額時先恢復 M5，再恢復 TD-DSN-KIDS，再派 TD-NF-PRF-STALE。恢復時用 `handoff/closed-agents.md` 的 session id 接續。
5. AGENTS.md 的「swe 同時最多 4 個」由 coordinator 改成 2 個。

### lead 決定 86：DEF-DSN-MULTIMAP 的做法（issue #210，triage 06e9088，2026-12-15）

背景：使用者試看 Disney+（main 7d19c2e）。登入、`getDeeplink`、`mediaPayload` 都成功，影片播放清單有多個 `EXT-X-MAP`，engine 不支援，停止播放。triage 報告 `docs/triage/DEF-DSN-MULTIMAP.md`。

1. 採用 triage 第 4 節的做法：
   - engine 依分段換 init segment。moov 內容不同時，先取出解碼器剩下的畫面，再重新設定。
   - 每個 discontinuity 區段算 1 個時間位移，照 `EXTINF` 接續。
   - 音訊也要支援。
2. 硬界線照第 5 節：
   - 不加密的部分也送 CDM `DecryptAndDecodeFrame`，不改走 libav。
   - 不略過片頭、配音卡等任何部分。
   - 金鑰不在 license 中、加密方式混用、有 TS 分段時，整部片停止播放。
3. triage 拆成 2 個任務。swe 上限是 2（決定 85），所以合成 1 個任務 DEF-DSN-MULTIMAP，由 1 個 swe 做：
   - 第 6.2 節的網址遮罩（`src/seek_index.rs`）是第 1 個 commit。
   - 第 4 節是第 2 個 commit。
4. 版本 0.4.0（D1-PLAY 的缺陷）。lead 建議排在恢復 M5 之前，理由是使用者已經實際試看 Disney+。排序由 pm 決定。
5. qa 在合併後照第 8 節確認結構，不在修正前另開任務。之後由 lead 安排使用者再試看 1 次（第 10 節）。
6. sa：REQ-MSV-061 的驗收加 1 個搜尋 `rg 'hmac=|psid=|aid=|did='`，0 筆（第 6.2 節第 4 項）。

### lead 接手回報（2026-12-16，交接單第 1～3 節，待 coordinator 確認）

- 沿用決定 82、85、86，Codex 手動檢查交接與回報。新工作階段 HERDR_PANE_ID 已從 w1A:p8X 變為 w1A:p8，與 roles.json、coordinator.json 一致，無須改路由。herdr status 及 agent get w1A:p8 仍回覆 Operation not permitted，尚未從伺服器確認 nf-lead 註冊狀態。
- PATROL-LEAD：請 platform 核對巡查通知。tools/patrol.py 先排除無名稱 agent，再只找 nf-lead，缺名時不產生 UNDERUSED、STALL。修正時從同 workspace 全部 agent 依 roles.json 的 lead pane 辨識，測試無名、同名不同 workspace、lead 缺席及忙碌情境，確認通知送達。依決定 85 同時上限 2，另核對 urgent 加額。待送達。
- Netflix status 仍為 USER-BROWSE w1A:pAJ EXPIRED，running pid 34592。隔離環境看不到該 PID，沒有這次 license released 的證據。保留租約與 pane，禁止另發。待宿主確認使用者結束、license released、無後續播放再收回租約並關閉該 pane。Disney+ 無 holder。

### TD-DSN-PLAY-NITS（issue #189、PR #204）複審回報，待同步 GitHub

- 獨立 reviewer 靜態審查 PASS，僅適用 3730f1f6aa5c5bc04414d66ca96cbbd3aec7be87。本機 main fe4049d，merge base 7d19c2e，git diff --check main...3730f1f 通過。未執行 build 或測試。
- src/disney_auth.rs:499、811、905–909 與 src/disney_play.rs:153、625 將 HTTP 429 判為服務暫時無法使用，涵蓋 switchProfile 與重試，保留登入資料。
- src/disney_play.rs:740–785、808 的 end 不阻塞，wait_sent 共用 3 秒期限。commands/play.rs:313–315、browse.rs:118–119 在介面退出後等待。
- GitHub 與 Herdr 未送達。恢復後先核對 PR 狀態、最新留言及完整 head。若 head 變更則重審，若仍開啟、版本相同且無更新判定，由 review 登錄結果，確認 PASS 與 head 相符後再通知 platform。
- 本機合併預檢：git merge-tree --write-tree main 3730f1f 成功，樹物件 dfd75a13919c826aaeac6d1420c944215dcba95e。相對 main fe4049d 的 5 個變更檔與審查版本逐檔相同，git diff --check 通過。未移動分支或執行合併。

### DEF-DSN-MULTIMAP（issue #210、PR #211）獨立靜態審查 FAIL，待同步 GitHub 與通知 swe-119

審查版本 a0632735d572bf01a4490269f1be3e14583dbb7f。本機 main fe4049d 合併預檢無衝突，git diff --check 通過。未編譯、測試或播放。以下兩項阻擋合併。

1. src/hls.rs:377、603–606。音軌候選清單缺 EXTINF 時，parse_media 將分段原文插入錯誤，open 直接輸出完整錯誤鏈。即使清單網址已遮罩，分段簽章仍可能外洩。移除錯誤中的原始 URI，改以分段編號辨識。測試絕對與相對分段 URI，包含路徑與查詢參數，確認完整錯誤及選軌日誌均無 hmac=、psid=、aid=、did= 及測試簽章值。
2. src/engine.rs:540–552、src/seek_index.rs:129–134。is_hls 使用日誌遮罩結果判斷副檔名，https://h/video~main.m3u8 的末段會變成 …，導致 load_index 誤走 MP4。格式判斷應使用原始網址去掉查詢與片段後的路徑，遮罩僅用於輸出。補測檔名含 ~ 或 =、大小寫、查詢與片段，另測只有查詢值以 .m3u8 結尾的 MP4。

恢復連線後先比對遠端 head；同版登錄 FAIL 並於 #210 退回 swe-119，更新同一 PR 後重審。若已有新版，先比對修正。

### lead 決定 87：Netflix 短距離快轉重用已下載分段（2026-12-16，待 SA、PM 評估）

使用者希望播放時先緩衝，降低快轉等待。main fe4049d 的 src/engine.rs:65、1241–1271、1878–1892 已有每路 2 段佇列與索引快取，但跳轉會換影音世代，缺少依目標重用已下載分段的機制。

1. 提案 G6-SEEK-BUFFER。先量測 Netflix 常用的 +10 秒及連按兩次，再評估前方 30 秒的預取目標。以現有記憶體預算和實際碼率限制，先保正常播放，不延長起播。SA 先釐清 REQ-PLAY-103 的 2 段限制與預取記憶體上限，不直接擴大佇列。版本、優先序交 PM。
2. 同次播放只在 RAM 保留原始加密影音分段。依內容、軌道、版本及分段範圍匹配，跳轉後用新世代重新送入原 CDM 路徑，禁止沿用舊畫面、PCM 或跨工作階段重用。完整命中時不重抓目標段，部分命中只補缺段。未命中維持現有跳轉，與 G6-SEEK-NFLOW 分開驗證。停止或換片時釋放。
3. 先用 Sintel 比較開關預取各 10 次，記錄命中率、目標分段重抓次數、frame_ms、resume_ms 中位數與 P95、記憶體峰值和額外下載量。覆蓋連按、暫停快轉、切音軌、超出範圍與慢網路。完整命中重抓 0 次，延遲須較基準下降，沿用 REQ-PLAY-020～024、102～103。Netflix 僅由 QA 取得租約後驗證。尚未派工或實作。

### lead 決定 88：DEF-UX-NEXT-TRANSITION 換集不顯示選集清單（2026-12-16，待 PM、SA、triage）

使用者回報每次換集都看到選擇清單，要求直接轉場。歸入 UX-NEXT 缺陷，對照 REQ-UX-031～033。main fe4049d 靜態定位：src/browse.rs:2860–2890 結束播放後先 after_play 再 play_next，3590–3611 先畫詳細頁再啟播並疊「準備播放」。docs/qa/UX-NEXT.md:38 曾記錄換集重開詳細頁。另 src/player_next.rs:9–11 無片尾時間時自然播畢返回詳細頁。待確認實際觸發分支。

- 從倒數結束、按「下一集」或 N，到下集第一幀，維持同一視窗與全螢幕狀態。使用不透明的播放器轉場，等待時可顯示下一集集名。禁止繪製或接受背景清單操作。跨季載入沿用同一轉場。仍先釋放本集 license，再請求下一集。
- 有明確下一集但缺少片尾時間時，於自然播畢直接接續，不提前截斷。保留主動選集、觀看片尾取消、自動連播確認、退出、最後一集與電影原有行為。啟播失敗須可重試或返回，禁止無限黑畫面。
- 以 browse --fake 在無頭環境驗證同季、跨季、無片尾時間、手動換集、慢載入、取消與失敗。逐幀檢查轉場期間詳細頁及選集清單繪製次數均為 0，驗證焦點、全螢幕、正確集數、授權順序與既有 10 秒上限。僅確認下一集有開始播放不足以驗收。

### lead 決定 89：D1-CATALOG T9（#146，2026-12-16）

已透過 GitHub 連接器核對 [#146 PM 留言](https://github.com/wusung/omniplay/issues/146#issuecomment-7756786899)，與 c92f0fe 一致，維持 Merged。交接單 handoff/D1-CATALOG-T9-qa.md 指定 QA 比對繼續觀看前 5 筆、固定 setId 與海報 HEAD。只查目錄，不播放。Herdr 仍拒絕連線，待確認 QA 可接手時間後才啟用限時交接，未發放帳號或租約。

### lead 決定 90：Netflix 第二路限次試用（2026-12-16）

- 使用者要求保留 USER-BROWSE，開發與 QA 共用另 1 路，由 QA 操作。現行 nflease.py 每服務單 holder、單 lease.lock、單 running_pid，revoke 會送 SIGINT。禁止用另設 NF_LEASE_DIR、覆寫狀態或跳過工具處理。原 w1A:pAJ 保留，不以逾期判斷觀賞結束。
- https://help.netflix.com/zh-tw/node/24926 標準 2、高級 4。實際方案與占用未知。https://help.netflix.com/zh-tw/node/29 指出停止後可能等待 5～10 分鐘。既有 NETFLIX-E123-qa 記錄曾在釋放後 0～2 分鐘仍發生 E123。
- platform 先開發 NF-LEASE-TRIAL，隔離測試、審查及合併後才啟用。請 SA 同步 REQ-MSV-031 試用例外，PM 登錄。QA 需要時先經 coordinator 確認方案至少兩路、另有空位及使用者觀賞狀態。檢查共用狀態安全後才發短租約，單次無頭試播 30 秒，確認 license released、歸還與原路不受影響。E123 僅停測試路，禁自動重試，至少等 10 分鐘再評估。未釋放則暫停新試播並回報。無法安全並行就維持單路。

### lead 決定 91：PATROL-LEAD（#212，2026-12-16）

lead 決定 91：限 PR #213 head 49e99afed47600c811490700cf34919689d49764，核准 platform 執行 tools/issue.py merge 213 --force。僅 tools/patrol.py、tools/test_patrol.py，屬開發工具，不列 v0.4.0 目標。只豁免版本範圍，保留 PASS、head、試合併、build、test、clippy，另跑巡查測試。若已在合併勿重複，若 head 變更請停下重審。不授權 git force push，不適用 #214。完成後附報告並通知 lead。

### lead 決定 92：NF-LEASE-TRIAL（#214，PR #215，2026-12-16）

1. 只限 PR #215 head f45e5a15dc8af61ea008608f4b5e4f9e361a0c14：核准 platform 執行 `tools/issue.py merge 215 --force`。
   - 只改 `tools/`，屬開發工具，不列 v0.4.0 目標。
   - `--force` 只豁免版本範圍。PASS、head、試合併、build、test、clippy 照常檢查，另外跑 `test_nflease.py`、`test_patrol.py`、`test_display_guard.py`。
   - head 變更時停下，重新審查。不授權 git force push。
2. 合併後，第 2 路的試用仍是關閉的。啟用照決定 90：
   - coordinator 先確認 3 件事：方案至少 2 路、另有空位、使用者觀賞的狀態。
   - lead 才明確啟用，發短租約給 qa。
3. review 第 2 輪的 3 個建議不擋合併。下次改 `nflease.py` 時一起處理：
   - `os.kill` 前再比對 1 次 start time。
   - 訊號 handler 移到 `Popen` 之前。
   - 持有 account.lock 時不送通知。

### lead 決定 93：DEF-DSN-PROGRESS（2026-12-16）

triage 報告 `docs/triage/DEF-DSN-PROGRESS.md`（e566bc5）。Disney+ 的進度回報每次都回 HTTP 400：網址的 `{condition}` 沒有替換，本文格式也不是網頁用戶端的信封批次。錯誤訊息共用播放請求的「已停止播放」，播放實際上沒有停。

1. 分 2 個任務：
   - `DEF-DSN-PROGRESS`：triage 第 6.1 節（網址換成 `fresh`、錯誤處理與 log 照實際行為、連續失敗不刷 log）。0.4.0。不需要帳號觀察，swe 名額空出時先派。範圍只有 `src/disney_play.rs`（含測試）。測試照 triage 第 8 節第 1～6 項。
   - `DEF-DSN-PROGRESS-BODY`：triage 第 6.2 節（信封批次）。等第 7 節的帳號觀察做完才派。版本由 pm 決定。觀察結果是只用 WebSocket 時，退回 triage 評估範圍。
2. 進度回報失敗不停止播放，不顯示在畫面上，只寫 log（research 6.3：進度回報不是播放的必要條件）。
3. 第 7 節的帳號觀察併進 DSN-ACCT-1，由 qa 用測試瀏覽器（CDP `127.0.0.1:9335`）的網頁版播放約 2 分鐘，中間暫停、繼續各 1 次。
   - 只記欄位名稱、型別與非帳號的值。不記 token、cookie、email、session id、設定檔 id。原始的請求內容不寫進檔案，只寫整理後的欄位表。
   - 網頁版播放占 Disney+ 的播放名額，和 omniplay 的播放錯開。
4. 硬界線：`client` 與 `data` 的裝置、SDK、播放器值只用網頁用戶端（Chrome on Linux）的值，不用 SG 的 Android TV 值（決定 56）。

### lead 決定 94：USER-UX-WEB 的圖片界線與 R-UXNAV 範圍（2026-12-16）

回答 `handoff/USER-UX-WEB.md` 第 3 節第 4、5 項與第 4 節（pm 8e879c6）。

1. **卡片圖上的服務角標（第 3 節第 4 項）：**
   - 卡片圖、海報、劇照是服務提供的內容圖片（REQ-BRW-072），照原樣顯示。程式不裁切、不遮蓋、不修改圖片。理由：裁切位置因圖而異，容易切到內容；現有的 `_665x375` 海報也照原樣顯示。
   - 服務對同一個欄位提供沒有角標的版本時，一律用沒有角標的版本。R-UXNAV 查出有沒有這種版本與取法。
   - 介面元件（按鈕、頂端列、卡片框、進度條、徽章）不可以畫服務的標誌，也不可以自己加「服務自製」之類的角標。這條照 REQ-UX-050，不放寬。
   - REQ 寫成：「優先用沒有服務角標的圖。服務只提供有角標的圖時，照原樣顯示，不裁切、不遮蓋。」不寫成「圖上不可以有服務的標誌」。
2. **片名圖（第 3 節第 5 項）：**
   - 片名圖（片子自己的片名字樣）算內容的圖片，不算服務的標誌。可以用在卡片與主打區，規則同第 1 點（優先用沒有角標的版本，不修改）。
   - 只用在它所屬的片子上。取不到片名圖時，用介面字型的文字片名。
   - `docs/ux-flow/research.md` 第 199 行「主打區不用片名標誌圖」是 UX-HOME 當時的範圍決定，不是硬界線。UX-HOME（PR #220）照原樣合併。主打區改用片名圖併進 UX-CARD，等 R-UXNAV 確認欄位。
3. **R-UXNAV 的範圍（第 4 節）：**
   - 頁面：節目、電影、最新熱門、我的頁面、按照語言瀏覽。每頁記資料來源（請求的種類、路徑或 GraphQL 操作名稱）、請求數、排的 `context` 名稱，以及 omniplay 現有的 `Source` 能不能直接重用。
   - 圖片：16:9 卡片圖與片名圖的欄位名稱、尺寸參數、有沒有沒有角標的版本。現有的 `_665x375`（`boxarts`、`interestingMoment`）有沒有角標。
   - 通知：資料來源、請求的時機（開頁時或定時）、是否需要另外的權限。定時輪詢的話寫出間隔。
   - 「看過的預告」排：資料來源與 `context` 名稱。只列片子，不播預告（REQ-UX-009）。
   - Disney+：同樣 5 頁在 Disney+ 有沒有對應（例如品牌頁、類型頁）。沒有時寫「只有 Netflix」。
   - 限制：只用網頁用戶端本身送的請求，不送網頁用戶端不送的請求。研究的 swe 只讀程式、公開的網頁程式碼與現有的觀察紀錄。需要帳號觀察時，寫出觀察項目交 lead，由 qa 用 lead 管理的測試瀏覽器執行（照 DSN-ACCT-1 的記錄方式：只記欄位名稱與非帳號的值）。
   - 交付：`docs/ux-flow/research-nav.md`。每項寫可行、有條件可行或不可行，以及 UX-CARD、UX-NAV 的範圍建議。
   - 研究任務，不排版號。platform 用 `--force` 合併（決定 69）。
4. sa 寫完 REQ 後，lead 照 pm 的順序派工：DEF-DSN-PROGRESS → R-UXNAV → UX-CARD → UX-NAV。

### lead 決定 95：DEF-DSN-MULTIMOOF（2026-12-16）

triage `docs/triage/DEF-DSN-STUTTER.md` 第 11 節（cdea0ce）。Disney+ 畫面一頓一頓的根因：HLS 的 1 個分段檔中有多組 `moof` 加 `mdat` 時，`FragRx::feed` 只回傳第 1 組，其他組的樣本沒有送進 CDM。DSN-SYNC-1 第 1 次 `avg_fps=9.04`（37.7%），和 72/192=37.5% 吻合。

1. 開缺陷任務 `DEF-DSN-MULTIMOOF`，0.4.0，排在下一個 swe 名額的第 1 位（在 TD-AV-TRACE、R-UXNAV 之前）。做法照 triage 第 11.4 節，測試照第 11.5 節。範圍 `src/engine.rs`（含測試），必要時 `src/mp4.rs`。DASH 路徑不改。
2. 不另做「只加 log」的確認改動。修正本身就印每段的組數（`moofs=N`），合併後 qa 重跑 DSN-SYNC-1 第 1 次的條件確認。組數是 1 且格數仍不足時，退回 triage。
3. 硬界線：每一組的影片樣本都送 CDM `DecryptAndDecodeFrame`，不改走 libav，不略過任何組。
4. TD-AV-TRACE 不取消，順序移到 DEF-DSN-MULTIMOOF 之後。修正後仍有卡頓時才用它量；沒有卡頓時，pm 可以降低優先順序。
5. DSN-SYNC-1 第 2、3 次等 DEF-DSN-MULTIMOOF 合併後，用新版本一起重跑。

### lead 決定 96：UX／UI 預設參考網頁版（使用者通用原則，2026-12-16）

coordinator 轉達使用者的通用原則：沒有特別指定時，所有 UX／UI（選片畫面、詳細頁、播放控制、選單、捲動、滑鼠與鍵盤操作）都完整參考 Netflix 網頁版的做法。品牌界線（REQ-UX-050、REQ-BRW-072）照舊。pm 記入 backlog 規則，sa 寫成通用 REQ。

lead 的套用方式：

1. **派工：** 每個有 UI 的任務，issue 的 Background 加 1 行「操作照 Netflix 網頁版（決定 96）」，並寫出這個任務對應的網頁版行為。網頁版的行為不清楚時，先列成觀察項目，由 qa 用測試瀏覽器觀察（只記操作與版面，不記帳號資料），不讓 swe 猜。
2. **review：** review 重點加 1 項：和網頁版的操作是否一致；不一致的地方 PR 要寫理由（例如硬界線、平台限制）。
3. **缺陷判定：** 使用者回報「和網頁版不同」的操作，算缺陷，不算需求變更。現有 REQ 和網頁版衝突時，以網頁版為準，請 sa 修 REQ。
4. **界線不變：** 不用服務的名稱、標誌、配色、字型、圖示。預告自動播放（REQ-UX-009）、會占播放名額或取得 license 的功能，照現有的決定，不因本原則自動加入。
5. **已排隊的任務：** DEF-DSN-SHOWKIND、DEF-SUB-MENU-SCROLL、DEF-BRW-HWHEEL、R-UXNAV、UX-CARD、UX-NAV 派工時都套用第 1 點。DEF-BRW-HWHEEL 的「一般滾輪在排之間移動」是否和網頁版一致，列進 qa 的觀察項目；觀察前先照派工內容修正平滑捲動被歸零的缺陷。

### lead 決定 97：UX-WINDRAG 的拖動做法（2026-12-16）

使用者指定：在影片畫面上按住左鍵拖動，移動整個視窗（像 mpv）。REQ-UX-052 的例外。pm 登錄在 0.5.0，TD-AV-TRACE 之後。需求：REQ-PLAY-044（ae747e4），門檻 6 個邏輯像素。本決定回答 REQ 留給 lead 的 2 件事：視窗移動的做法、X11 驗收的拖動方式。

**做法：** 用 egui 的 `ViewportCommand::StartDrag`。不自己寫 Wayland 或 X11 的程式。

- egui-winit 0.38（`egui-winit-0.38.0/src/lib.rs` 第 1981 行）收到這個指令時呼叫 winit 的 `Window::drag_window()`。
- Wayland：winit 0.30 送 `xdg_toplevel.move`，用最後 1 次按下按鍵的 serial。視窗管理員接手指標，移動視窗。
- X11（含 XWayland）：winit 送 `_NET_WM_MOVERESIZE`。egui-winit 只在視窗有焦點時送，避免 X11 一直占住指標。
- 2 種後端都要在左鍵還按著時送。放開後再送，視窗管理員不處理。
- 不加新的相依套件。

**狀態機（`src/ui.rs` 影片區的點選處理，第 1329～1357 行）：**

1. 按下：位置在影片區，不在控制列、返回鈕、選單內，不是全螢幕，沒有開選單。記下按下的位置，進入「可能拖動」。
2. 按著移動超過門檻：送 1 次 `StartDrag`，進入「拖動中」。取消 `pending_click`，這次按下不算單擊，也不算雙擊的第 1 下。門檻 6 個邏輯像素（REQ-PLAY-044）。
3. 放開時沒有超過門檻：照現有的單擊與雙擊規則。
4. 雙擊的判定：第 2 下按下後移動超過門檻時，改成拖動，不切換全螢幕。所以雙擊的切換從「第 2 下按下時」改成「第 2 下放開時，且沒有超過門檻」。延遲只多 1 次按下到放開的時間。
5. 拖動結束時，視窗管理員接手指標，程式可能收不到放開的事件。下列任一事件發生時，回到閒置狀態：
   - 下一次按下。
   - 指標離開或進入視窗。
   - 視窗焦點改變。
   - 視窗位置改變後的第 1 個指標事件。

   回到閒置狀態時，不觸發任何點選動作。
6. 全螢幕、選單開著、控制列或返回鈕上按下：不進入「可能拖動」，行為和現在相同。
7. 內嵌在選片視窗的播放器：移動的是選片視窗，同一套規則。

**log：** 每次拖動 1 行 `[ui] t=<秒> window drag start`。不印座標以外的資料。

**驗收的限制：**

- 無頭 KWin（`tools/headless.sh`）沒有實體指標。`NFVIEW_UI_SCRIPT` 的事件只進 egui，不經過視窗管理員，所以量不到視窗真的移動。
- swe 做：狀態機的單元測試（門檻內放開、超過門檻、雙擊的第 2 下拖動、全螢幕、控制列、選單、收不到放開事件）。用 `NFVIEW_UI_SCRIPT` 加拖動的測試動作，驗收送出 `StartDrag` 的 log，而且沒有 `pause` 與 `fullscreen` 的 log。
- X11 的實際移動（REQ-PLAY-044 驗收 (3)）：用無頭顯示的 X11 模式（`tools/headless.sh` 的 XWayland）與 `xdotool`（`/usr/bin/xdotool`，XTest）。步驟：
  1. `xdotool search --pid <omniplay 的 PID>` 找視窗，`xdotool getwindowgeometry` 記位置。
  2. `xdotool mousemove <影片畫面中央>`、`mousedown 1`、分 10 步 `mousemove_relative 10 0`（每步隔 20 ms）、`mouseup 1`。
  3. 再用 `getwindowgeometry` 記位置。x 增加 ≥ 80 px，y 變化 ≤ 20 px。
  4. 同樣的步驟移動 5 px，位置不變，log 有 1 次播放狀態切換。
- 下列情況時，PR 附指令與輸出，寫「X11 實測不可行」，不擋判定。X11 的實際移動改由使用者確認。
  - XWayland 不接受 XTest 的指標事件。
  - KWin 不處理 `_NET_WM_MOVERESIZE`。
- 這是 swe 在自己 worktree 的驗收，只用 Sintel。不開在使用者桌面。
- 實際移動由使用者自己試看時確認。lead 在合併後通知 coordinator。

**範圍：** `src/ui.rs`（含測試）、`docs/usage.md`。不改 `src/browse.rs`。要改其他檔案時先在 issue 說明。

### lead 決定 98：每個服務 2 個租約（使用者指示，2026-12-16）

coordinator 轉達使用者的指示：租約上限改成每個服務 2 個。使用者持有 1 個時，qa 或開發可以再取 1 個。使用者同意啟用 Netflix 第 2 路，這就是決定 90 要的 coordinator 確認。

1. **Netflix 第 2 路：** lead 已執行 `nflease.py trial on`（`trial: on`）。
2. **目前發不出第 2 路：** `tools/nflease.py` 第 77 行規定，主租約的持有者是 `USER-BROWSE` 時才能發第 2 路。現在主租約是 `USER-DSN`（使用者在 `w1A:pBD`）。lead 不重發使用者的租約，以免中斷使用者的播放。
3. **工具任務 LEASE-2WAY（platform）：**
   - Netflix：主租約的持有者是使用者的任何任務（任務 ID 以 `USER-` 開頭）時，都可以發第 2 路。
   - Disney+：比照 #214 加第 2 路（`--service disney --slot trial`）。同時播放數超過上限時（`src/disney_play.rs` 的 `PlayError::Quota`），照 E123 的規則處理：停止第 2 路、封鎖、不自動重試、通知 lead 與 coordinator。
   - 第 2 路的其他限制照決定 90 與 #214：
     - 持有者是 qa。
     - 無頭播放，每次最多 `NF_TRIAL_MAX` 秒。
     - 要確認 license 釋放。
     - 第 2 路的指令不對主租約的播放送訊號。
   - 隔離測試、review、合併後才啟用。Disney+ 的第 2 路由 lead 執行 `trial on --service disney`。
4. **第 1 次實播：** 能發第 2 路後，lead 發給 qa。qa 照決定 90 播 30 秒，寫 `docs/qa/NF-LEASE-TRIAL.md`：license 已釋放、已歸還、使用者的播放沒有受影響。
5. **網頁版觀察：** 第 2 路只用於 omniplay 的無頭播放。UX-OBS-1 用測試瀏覽器，播放不經過 `nflease.py run`，所以仍用主租約，等使用者的播放結束。第 1 次實播通過後，lead 再評估第 2 路能不能用於網頁版觀察。

### lead 決定 99：海報快取的路徑（qa `docs/qa/M6.md` 第 49 行，2026-12-16）

**判斷：** 缺陷。TD-RENAME-DIRS 漏改海報快取的路徑。

- REQ-CLI-054 的對照表（`docs/requirements/cli.md` 第 75 行，lead 決定 58）：`~/.cache/nfview/` 改成 `~/.cache/omniplay/`，舊快取不搬，重新下載。
- 程式仍用舊名稱：`src/poster.rs` 第 97 行 `base.join("nfview/posters")`。`src` 內其他路徑都已改成 omniplay（`rg` 只剩這 1 處與搬移程式）。
- 文件也還是舊名稱：REQ-PLAY-113（`player.md` 第 171 行）、`browse.md` 第 20、97 行、`docs/usage.md` 第 57 行。這些是 REQ-CLI-054 之前寫的，以 REQ-CLI-054 為準。

**做法（DEF-POSTER-CACHE-PATH）：**

1. 新路徑：`$XDG_CACHE_HOME/omniplay/posters/`。沒有設定 `XDG_CACHE_HOME` 時用 `~/.cache/omniplay/posters/`。
2. 舊的 `~/.cache/nfview/posters/` 不搬、不讀、不刪。
3. swe 的範圍：`src/poster.rs`（含測試）、`docs/usage.md` 第 57、82 行。
4. sa 修 REQ-PLAY-113、`browse.md` 第 20、97 行、REQ-MSV-063 的目錄清單。
5. 版本建議 0.4.0：REQ-CLI-054 是 0.4.0 的需求，只改 1 行程式。v0.4.0 還沒切線。排序由 pm 決定。

### lead 決定 100：BRAND-ICONS 由臨時 tab 做（2026-12-16）

coordinator 轉達使用者的新需求：omniplay 的 icon 與 banner 設計稿，5 種風格，1 個 HTML 頁面並排比較。

- 執行者：臨時 tab `design-1`。只寫 `docs/brand/` 的設計稿，不改程式，不佔 swe 名額（swe 名額 2 個是開發程式用，決定 85）。流程照 issue：PR、review、platform 合併。
- 位置：`docs/brand/index.html`，各風格的 SVG 在 `docs/brand/<風格代號>/`。
- 版本：不排版號，不在執行檔內，不擋出版。合併時版本範圍檢查要豁免，同決定 92。
- 界線：原創，不用任何服務的名稱、標誌、配色、字型。頁面不載入外部資源。
- 完成後 lead 把檔案路徑回報 coordinator。

### lead 決定 101：正體字幕轉台灣用語（使用者需求，2026-12-16）

使用者需求：字幕語言是正體中文時，把大陸用語轉成台灣用語。只轉用詞，其他語言與簡體字幕不動。使用者附了 opencc-js 的驗證結果與歧義詞清單。

**判斷：** 可行。omniplay 自己解析字幕（`src/subs.rs` 的 `parse` 產生 `Track`），字幕軌的語言來自 manifest，不需要網頁版那種攔截 fetch 的做法。

**做法（TD-SUB-TWTERMS，暫名）：**

1. 位置：字幕解析成 `Cue` 之後、交給畫面之前，轉換每個 `Span` 的文字。整份字幕轉 1 次，不在每格畫面轉。標籤、時間碼、樣式不受影響。
2. 條件：字幕軌的語言是 `zh-Hant`、`zh-TW`、`zh-HK`（HK 也轉成台灣用語）。其他語言、`zh-Hans`、圖片字幕不轉。本機字幕（`--subs`）依檔名或設定的語言判斷，不確定時不轉。
3. 字典：OpenCC 1.4.2 的 `t→twp`（正體轉台灣用語含詞組）。
   - OpenCC 與 opencc-js 最新的正式版都是 1.4.2（2026-08-22）。1.5.0-beta.0（2026-09-21）是測試版，不用。
   - Rust 實作優先選純 Rust（例如 `ferrous-opencc`），不連結 C 函式庫。純 Rust 套件有沒有 `t2twp` 的字典是 **[不確定]**，swe 先確認。沒有時，把 OpenCC 1.4.2 的 TW 詞組字典（Apache-2.0）放進 repo，自己做最長比對。
4. 補充表與例外表：
   - 補充：`點贊→按讚`、`質量→品質` 等 OpenCC 沒有轉的詞。
   - 例外：歧義詞不換，例如「項目」「文件」「質量（物理）」「登錄」。原則是不確定就不換。「質量」放在補充表或例外表，由 sa 依語料決定。
   - 2 個表放在 1 個資料檔，swe 不在程式中寫死。
5. 開關：預設開啟。設定或環境變數可以關閉，sa 定名稱。log 印 1 行 `subs twterms on lang=<語言> changed=<改動的字數>`，不印字幕內容。
6. 界線：字幕不是加密內容，在本程序內轉換可以。不送任何新請求，不下載字典（字典隨程式提供）。介面不用服務名稱。
7. 驗收語料：
   - 使用者的 5 句、歧義詞 4 個、OpenCC 漏轉的 2 個。
   - 不該轉的句子：簡體、英文、已是台灣用語。

**分工：** pm 登錄並排版本（建議 0.5.0）。sa 寫 REQ：語言條件、補充表與例外表的內容、開關、驗收語料。lead 在 REQ 完成後派工。

### lead 決定 102：台灣用語轉換加畫面上的開關（使用者需求，2026-12-16）

使用者要求「正體中文校正要有選項可以開關」。REQ-PLAY-059 已有命令列參數與環境變數，這次加畫面上的開關。

1. 位置：播放器的音軌與字幕面板（`src/player_menu.rs`）。字幕欄的下方加 1 個切換項目「台灣用語」，顯示目前的狀態（開、關）。
2. 只在目前的字幕軌符合 REQ-PLAY-057 的語言條件時可以切換。其他語言時項目顯示停用。
3. 切換後 1 秒內，畫面上的字幕換成轉換後或原始的內容。播放不中斷，不重新下載字幕。做法：保留原始的 cue，切換時重新套用或還原。
4. 記住選擇：存在 `~/.config/omniplay/settings.json`（新檔，寫法照 `svcconfig` 的暫存檔、0600、`rename`），下次播放沿用。優先順序：命令列參數 > 環境變數 > 畫面上記住的選擇 > 預設（開）。
5. 鍵盤可以操作，按鍵寫進 `docs/usage.md`。介面只用文字與中性色。
6. 本項併進 TD-SUB-TWTERMS（還沒有派工），Scope 加 `src/player_menu.rs` 與設定的讀寫。sa 補 REQ-PLAY-059。

### lead 決定 103：待使用者回答的事，agent 先自己決定（使用者問，2026-12-16）

使用者問 lead、qa、pm、sa 能不能自己決定待回答的 6 件事。只有要使用者的帳號操作、使用者的桌面、使用者自己的 session 才問使用者。其他依下表處理。

| 項目 | 處理 |
|---|---|
| 試看何時結束 | 使用者的租約過期就收回，不等使用者回答。使用者的程序不停止。使用者再播放時用第 2 路，每個服務上限 2（決定 98） |
| Disney+ 的設定檔切換、Netflix 的設定檔切換 | 不切換。qa 記「未驗證」：REQ-PRF-020 後半、REQ-PRF-013、TD-NF-PRF-STALE |
| 兒童設定檔 | 不選。qa 只記選單上有沒有兒童標示，其他記「未驗證」 |
| D1-LOGIN-BROWSER 的真實登入 | 暫緩。pm 保留為 Pending，使用者主動提出時再做 |
| Disney+ 測試瀏覽器開在使用者桌面 | 使用者同意（2026-12-16 22:4x）。DSN-ACCT-1 開始時，lead 開在使用者桌面（CDP 9335），做完就關 |
| 恢復 coordinator session | 問使用者 |

2026-12-16 22:31，USER-DSN 租約已過期（20:44）。使用者的 `omniplay-dev browse`（PID 22373）還開著，lead 不停止它。lead 收回 USER-DSN，把 Netflix 主租約發給 qa 做 UX-OBS-1。

### lead 決定 104：重新登入畫面的 `Q`（DEF-RELOGIN-Q，2026-12-16）

pm 登錄 DEF-RELOGIN-Q：選片畫面的重新登入畫面開著時，按 `Q` 不會結束程式。

1. 預期行為：重新登入畫面開著時，按 `Q` 結束程式。和設定檔選單相同（`docs/usage.md` 第 886 行：`Esc` 關閉選單，`Q` 結束程式）。選片畫面的其他地方，`Q` 也是結束程式（第 883 行）。
2. `Esc` 與「取消」照舊：關閉重新登入畫面，回到選片畫面（REQ-MSV-041）。
3. 結束前照 REQ-PLAY-090 的順序收尾。重新登入畫面開著時沒有播放，沒有 license 要釋放。背景的登入檢查（REQ-MSV-042）照一般結束停止，不再讀登入資料檔。
4. 對照的 REQ：sa 在 REQ-MSV-041 加 1 句與 1 項驗收：「按 `Q`，程序 2 秒內結束，結束碼 0」。用 REQ-MSV-040 的注入變數開啟畫面，Netflix 與 Disney+ 各做 1 次。
5. 驗收用 `NFVIEW_UI_SCRIPT` 送 `Q`，不用真實帳號。`docs/usage.md` 的重新登入畫面段落加 `Q` 的說明。

### lead 決定 105：UX-OBS-1 之後的 4 項（2026-12-16）

pm 的請求見 `handoff/UX-OBS-1-pm.md` 第 4 節。觀察紀錄是 `docs/qa/UX-OBS-1.md`（6fb3e13）。sa 已改 REQ（06c49fe）。

**1. UX-PLAYFLOW 的範圍與拆法**

- 不拆，1 個任務。網頁版的流程大多已有對應的實作：
  - 詳細頁開在首頁上方：UX-DETAILS。
  - 返回鍵回到詳細頁：DEF-PLAY-BACK。
  - 片尾自動換集：DEF-UX-NEXT-TRANSITION。
- 本任務只補 REQ-BRW-020、022、024 與 REQ-UX-006、010 的驗收中沒有通過的部分。做法：swe 先在基底逐條執行這些驗收，在 PR 列出每條的結果，再只修沒有通過的項目。預期要修的有 2 項：
  - 「繼續觀看」的卡片改成開詳細頁，不直接播放。
  - 點詳細頁外面時關閉詳細頁。
- 「繼續觀看直接播放」作廢（REQ-UX-006 已改）。UX-CARD 拿掉這一項。
- 基底用 `origin/UX-NAV-BAR`（含 UX-HOME、UX-DETAILS）。PR 在 #257 之後合併。
- `Esc`、`Q` 先照 REQ-BRW-024 保留。使用者回答拿掉時，再開 1 個小任務。
- 不播預告（REQ-UX-009）。hover 展開卡片屬於 UX-CARD，不在本任務。

**2. DEF-SUB-MENU-CLOSE-POS 的做法**

- `src/player_menu.rs`：字幕的「關閉」改成捲動清單第 1 項，不再固定在上方，和其他字幕一起捲動。
- 鍵盤的焦點順序不變：「關閉」仍是字幕欄的第 1 項。用方向鍵移到「關閉」時，清單自動捲到最上方。
- 開面板時捲到目前選中的項目（REQ-UX-054）。選中的是「關閉」時，清單在最上方。
- 可見範圍的計算拿掉「關閉」固定區的高度。
- TD-SUB-TWTERMS（#255，等切線）也改 `src/player_menu.rs`，加「台灣用語」開關。所以基底用 `origin/TD-SUB-TWTERMS`，PR 在 #255 之後合併。
- 驗收：REQ-UX-054。另加 1 張截圖：清單捲到最下方時，「關閉」不在畫面內。

**3. UX-OBS-2 的交接單**

lead 寫 `wt/lead-build/ux-obs-2.md`。R-UXNAV 觀察的租約歸還後，再發 UX-OBS-2 的租約。

**4. DEF-BRW-VWHEEL：捲出畫面時的焦點**

- 直向滾輪只捲動頁面，不移動焦點。
- 焦點所在的排完全捲出畫面時，焦點移到畫面內的排：
  - 往下捲時，移到第 1 個完整看得到的排。
  - 往上捲時，移到最後 1 個完整看得到的排。
  - 欄位置保留排內的同一個位置。新排的卡片較少時，移到最後 1 張。
- 焦點移動時不自動捲動頁面，也不展開卡片（REQ-UX-004：鍵盤焦點不展開）。
- 之後按方向鍵，從新的焦點移動。移動後焦點的排要在畫面內，必要時才捲動。
- 滑鼠停在卡片上時照 REQ-UX-004，和焦點無關。
- 驗收加 1 項：焦點在第 1 排，往下捲到第 1 排完全不在畫面內，按右鍵 1 次。焦點在畫面內的排，頁面沒有跳回第 1 排。

### lead 決定 106：R-UXNAV 觀察的後續（2026-12-16）

觀察紀錄：`docs/qa/UX-OBS-1.md` 的「R-UXNAV 觀察」（109f58c）。

1. **`pageId` 是 UUID：** 判定為頁面的識別值，不是登入資料。但它可能依帳號或設定檔而不同，所以值不寫檔。只記下列 4 件事：
   - 格式：UUID 的版本位元（第 13 個字元），長度。
   - 同一頁重新開啟 2 次，值相同或不同。
   - 不同頁之間，值相同或不同。
   - 換頁後 `FetchMoreSections` 的 `pageId` 和開頁的值相同或不同。
   比較只在記憶體做，輸出只有「相同」「不同」。其他變數的值照原規則。`pageId` 以外的 UUID 命中仍照原規則停止。
2. **補觀察併進 UX-OBS-2 的租約：** 不另外申請。UX-OBS-2 的交接單加第 5～7 項：
   - 5：n2 重跑（O-1～O-5），用第 1 點的 `pageId` 規則。
   - 6：O-7 的圖片參數（n3 的請求清單），照原規則記錄。
   - 7：O-8 的自製片。從節目或電影頁找 1 部有自製標示的片，記錄卡片圖有沒有角標與片名字樣。找不到時記 **[不確定]**。
3. **頂端列（sa 第 1 點）：** 網頁版沒有「我的頁面」。`nav-myProfile` 連到 `/browse/my-list`，就是「我的清單」。
   - 頂端列只留「我的清單」，拿掉「我的頁面」。「我的清單」開 `NavPage::My` 的頁面。項目變成 8 個：首頁、節目、電影、最新熱門、我的清單、按照語言瀏覽、搜尋、設定檔。
   - UX-NAV-DSN 用 `NavPage::My` 做 Disney+ 片單頁，這頁也放在「我的清單」。
   - 913 px 的視窗只看到這些項目。較寬的視窗是否另有「我的頁面」，UX-OBS-2 用 1920 px 寬確認。有的話再加回。
   - 實作放在 UX-NAV-MY：改頂端列的名稱與項目數，不另開任務。
4. **按照語言瀏覽（sa 第 2 點）：** 照觀察改成格狀清單加 2 個下拉選單，不是排。sa 依觀察改 REQ-UX-060 的這一頁。UX-NAV-LANG 照新的 REQ 做。
5. **看過的預告（sa 第 3 點）：** 這次沒有找到。UX-NAV-MY 只做清單。UX-OBS-2 用 1920 px 寬再找 1 次。還是找不到時，pm 從 REQ-UX-062 拿掉。
6. **卡片的片名（sa 第 4 點）：** 網頁版的卡片圖已有片名字樣，卡片下方沒有文字。omniplay 照網頁版：卡片有圖時，不顯示下方的片名文字。沒有圖時，顯示片名文字（REQ-UX-063 的備用）。放在 UX-CARD。
7. **通知鈴（sa 第 5 點）：** 照觀察寫。未讀只顯示 1 個點，不顯示數字。滑鼠停留或點選都開清單。資料來源還不確定（首頁內嵌快取的 `notifications(...)` 沒有解析）。UX-NOTIFY 等 UX-OBS-2 的第 5 項（n2）有結果再決定可不可行。

### lead 決定 107：會卡住的流程與改法（使用者要求，2026-12-17）

使用者要求檢查流程中會卡住的地方，並改善。lead 找到 6 個，處理如下。

| # | 卡住的地方 | 這次的例子 | 改法 |
|---|---|---|---|
| 1 | 新模組都在 `src/lib.rs` 的同一處加 `pub mod`，平行的分支互相衝突 | #191、#194 和 #187 衝突 | lead 派工前先在 main 建空檔與 `pub mod` 行（AGENTS.md 已有這條，lead 沒有照做）。之後派工一律照做 |
| 2 | 只有清單行或 `Cargo.lock` 的衝突，也要等 swe 名額 | #191、#194 等名額 | platform 可以自己解「機械式衝突」，見下方規則 |
| 3 | 下一版的 PR 堆在佇列，等切線時和 main 的差距變大 | 0.5.0 有 11 個 PR 等切線 | 切線條件只看「目標任務已合併」。條件式或要使用者帳號的任務不放進目標任務，改用 hotfix 或下一版（照決定 103 的例外） |
| 4 | 疊在一起的分支（UX-HOME → UX-DETAILS → UX-NAV-BAR）照順序合併時，下層的 PR 和 main 衝突 | #220、#226 衝突，#257 沒有 | 合併最上層 PASS 的 PR。下層的 commit 已在其中，下層的 PR 隨它合併後關閉，不另外解衝突 |
| 5 | `/tmp`（32G tmpfs）被 build 產物塞滿，build 與 Bash 輸出失敗 | rc.1 第 1 次 build 失敗、swe-141 停住 | platform 合併後刪除該 swe 的 scratchpad 中的 `target/`（絕對路徑）。lead 關 swe tab 時檢查 `df -h /tmp`，用量超過 80% 時清理已關閉的 swe 的 `target/` |
| 6 | qa 的停止條件「有其他 omniplay 程序就停」被使用者自己長時間開著的程序擋住 | 使用者的 `omniplay-dev browse` 開了數小時 | 使用者的程序（不是 qa 或 swe 開的、pane 不是 qa）不算。qa 記下 PID 並繼續，不停止它。只有在播放中（log 有 `license ok`）才算佔用名額 |

**機械式衝突的規則（第 2 項）：**

- 範圍只有 3 種：
  - `src/lib.rs` 與 `commands/mod.rs` 的清單行：2 邊都保留，照字母序。
  - `Cargo.lock`：用 `cargo update -w` 重新產生，不升級其他套件。
  - `docs/usage.md` 中 2 邊各自新增的段落：2 邊都保留，不改內容。
- platform 在 `../wt/platform-merge` 把 main 合併進功能分支，解完衝突、build、`cargo test`、clippy、regress 都通過後，在功能分支 commit 合併，再照常合併到 main。
- 合併 commit 的訊息寫 `<TaskID>: merge main (mechanical conflict: <檔案>)`。測試報告列出解了哪些行。
- 其他衝突（程式內容、同一段文字）照舊退回 swe。
- AGENTS.md 的 platform 角色「不改功能程式碼」不變：清單行、lock 檔與段落並存不算功能程式碼。coordinator 更新 AGENTS.md 的說明。

**決定 107 補充（2026-12-17）：** 機械式衝突加第 4 種：同一行 `use` 的匯入清單，2 邊各加了不同的名稱。解法是取 2 邊的聯集，照原本的排序。build、clippy 沒有 `unused import` 警告才算解完。例子：#263 的 `commands/browse.rs` 第 36～40 行（`NavPage`、`PageError` 與 `events`）。

### lead 決定 108：rc.1 第 2 段之後的 2 個條件式任務（2026-12-17）

pm 的請求：DEF-NF-WEB-ORDER 要不要交 triage，TD-AV-TRACE 依 DSN-SYNC-1 的 `avg_fps` 決定。

1. **TD-AV-TRACE：不派，維持條件式。**
   - DSN-SYNC-1 第 2、3 次只有 1 路播放：`avg_fps` 23.93（303 秒，`dropped=0`）與 23.56（67 秒，中途切音軌，`dropped=1`）。內容是 23.976 fps，沒有卡頓（`docs/qa/DSN-SYNC-1.md` 第 118、126 行）。
   - 第 1 次的 9.04 和使用者的播放重疊，不算。
   - 前提：之後的 qa 報告或使用者回報 Disney+ 卡頓時才派。
2. **DEF-NF-WEB-ORDER：交 triage，排在 DEF-DSN-PROGRESS 的 HTTP 400 之後。**
   - 第 1 步只查程式與公開協定，不用帳號。
   - 比較 omniplay 與網頁版的首頁、搜尋請求。看參數差在哪裡：列種類、數量、語言、設定檔。
   - 需要網頁版的實際請求時，triage 寫觀察計畫交 lead，由 qa 執行。只開網頁、不播放，不需要租約。自我掃描照 R-UXNAV 的規則。
   - 查出可以修時，triage 寫修正交接單，pm 改成 0.5.0 目標任務。只是個人化或時間差時，pm 依結果改 REQ-UX-052 的驗收或取消本任務。

### lead 決定 109：promote 只檢查切線表的任務（2026-12-17）

platform 回報 `promote 0.4.0 --check` 是 WAIT（`wt/lead-build/platform-promote-040.md`）。22 項都是 pm 列為不用 rc 報告的任務：研究、開發工具、第 2 段分支。

- 原因：`cmd_promote` 的任務清單取自 rc 報告的「任務（相對 v0.3.1）」，這是 main 上所有的合併。pm 的例外只寫在 handoff，工具讀不到。
- 選方法 1：改 `tools/release.py`。不補 20 份空的 qa 報告，以免每版重做。
- 改法：
  1. `promote X.Y.Z` 的任務清單改取 `docs/releases/next.md` 版號表中 `X.Y.0` 那一列的第 3 欄（任務清單）。
  2. 版號表沒有這一列時，照舊用 rc 報告的清單。
  3. 其他檢查不變：backlog 是 Done 或 Redo，qa 報告寫明 rc 版本，changelog 有該版段落。
  4. 補 1 個測試或 `--check` 的實測：0.4.0 的 WAIT 只剩切線表內的任務。
- 由 platform 改。這是出版工具，不是播放器的功能程式碼。commit 訊息寫 `platform: release.py promote reads next.md cut list (lead decision 109)`。
- 改完 platform 執行 `promote 0.4.0 --check`。READY 時直接 promote，不再問 lead。

### lead 決定 110：UX-OBS-2 的結果（2026-12-17）

觀察紀錄：`docs/qa/UX-OBS-2.md`（`3017fdd`）。

1. **電影播完（第 9 項，REQ-BRW-022 (4)）：**
   - 網頁版停在播放頁的播完畫面。不回詳細頁，不自動播放推薦的片。
   - omniplay 照網頁版：電影播完時停在播完畫面，有「返回瀏覽」。按「返回瀏覽」或 `Esc` 回到開始播放前的畫面。
   - 推薦另 1 部片、背景預告、評分按鈕不做。理由：要另外的 API，資料來源還沒有觀察。
   - sa 依觀察改 REQ-BRW-022 (4)。pm 登錄 DEF-PLAY-END-MOVIE，`docs/usage.md` 第 397 行一起改。
2. **方向鍵（第 2 項）：** 網頁版的方向鍵只捲動頁面，卡片之間用 `Tab`。omniplay 保留方向鍵移動焦點（REQ-UX-002），不照網頁版改。理由：omniplay 要能只用鍵盤操作。
3. **寬視窗的頂端列（第 8 項）：**
   - 1920 px 寬時，對應的項目文字是服務名稱加「我的」。
   - 路徑是 `/browse/my-list`，就是我的清單頁。
   - omniplay 維持「我的清單」，不加「我的頁面」。項目名稱不用服務名稱（硬界線）。「看過的預告」排仍然沒有，pm 從 REQ-UX-062 拿掉。
4. **季選單（第 4 項）與 pageId（第 5 項）：** 記 [不確定]，這次不重跑。
   - 季選單：UX-DETAILS 的做法不變。之後有其他 Netflix 觀察時，順便取得。
   - pageId：開頁時沒有值，UX-NOTIFY 仍然不能判定可不可行，維持條件式。
5. **片尾倒數（第 3 項）：** 片尾前 8 秒出現倒數，約 3 秒後換下一集，下一集從第 32 秒開始。sa 和 DEF-UX-NEXT-TRANSITION 的 REQ 比對。有不同時，pm 另外登錄，不在本決定派工。

### lead 決定 111：DEF-NF-WEB-ORDER 的判讀（2026-12-17）

triage 的判讀：`docs/triage/DEF-NF-WEB-ORDER.md` 第 7 節。qa 的觀察：`docs/qa/DEF-NF-WEB-ORDER-obs.md`（`5176664`）。

1. **首頁：** 網頁版重新整理後，前 8 排有 5 排改變。排名稱與順序每次載入都變，不是 omniplay 的缺陷。
   - sa 改 REQ-MSV-001 與 REQ-UX-052 的首頁驗收，改成不依順序的條件（照第 7.1 節的建議）。
   - 改用 Pinot（第 5.1 節）不當作缺陷修正。pm 登錄技術債 TD-NF-HOME-PINOT，版本條件式。
   - TD-NF-HOME-PINOT 的前提：`loco` 回錯誤或回空的排。或者 swe 名額空著，而且其他任務都在等相依。
2. **搜尋：** 2 邊各自穩定，差異固定。原因是 omniplay 的請求過舊，可以修。
   - qa 做 O3（第 7.3 節）：只開網頁，不播放，不需要租約。
   - O3 完成後，triage 補完交接單，pm 登錄 DEF-NF-WEB-ORDER-SEARCH（0.5.0）。lead 再派工。
   - 新的查詢 id 失效時回錯誤，不改用舊的 id。
3. DEF-NF-WEB-ORDER 本身在 DEF-NF-WEB-ORDER-SEARCH 登錄後由 pm 關閉。

### lead 決定 112：UX-CARD 展開卡片的進度與集名的資料來源（2026-12-17）

來源：`handoff/USER-UX-HOVERCARD.md` 第 2 點、`handoff/HOVERCARD-ORDER-pm.md` 前提 2、REQ-UX-004（`9aa5dc5`）。

1. **電影：** 首頁的資料已有 `runtime` 與 `bookmarkPosition`（`catalog::TitleRef` 的 `runtime_s`、`bookmark_s`）。進度條與「已看/總分鐘」用這 2 個值，不加請求。
2. **影集：** 首頁的資料只有影集本身的欄位，沒有「目前這一集」的集名、季、集數與進度。要另外讀。
   - 讀法：Falcor `["videos", <id>, "current", ...]`，和詳細頁現有的 `current` 請求相同（`Catalog::details`，`docs/qa/R-UXDATA-obs.md` 第 109 行）。欄位加 `title`、`runtime`、`bookmarkPosition`。
   - 不用網頁版的 `MiniModalQuery`（GraphQL）。它的查詢 id 沒有觀察記錄。
   - 時機：卡片開始展開時（停留 0.4 秒後）用背景工作讀 1 次，不在滑鼠經過時讀。結果依片子 id 快取到首頁重新載入。網頁版每次展開也送 1 個請求，次數相同。
   - 集數：`summary` 有沒有集數 [不確定]。swe 依 qa 的原始紀錄確認。沒有集數時，只顯示季與集名。
   - 讀不到或失敗時，卡片照常展開，不顯示進度與集名。log 印 1 行，不印片名。
3. **服務介面：** 讀取放在 `Source` 的新方法，預設回傳空值。沒有這個資料的服務（Disney+、假資料以外）不顯示進度。所有包裝層（`Delayed`、`browse::Injected`、`NetflixLogin`）都要轉送，並有測試（同 DEF-NEXT-START-POS 的做法）。
4. **假資料：** `tests/fixtures/browse` 補 1 部有進度的電影與 1 部有目前集的影集，供 REQ-UX-004 的驗收使用。
5. 這個決定滿足 pm 的前提 2。下一個 swe 名額照 pm 的順序派：TD-DEBUG-TEST-DELTA，再來是 UX-CARD。

**決定 112 補充（2026-12-17）：「繼續觀看」排的影集進度**

來源：REQ-UX-006（`158b34c`）的待決事項。

1. swe 先確認首頁資料。影集節點有目前集的 `bookmarkPosition` 與 `runtime` 時，直接用，不加請求。
2. 首頁資料沒有時，另外讀。條件如下：
   - 只讀「繼續觀看」排。其他排的影集卡片不畫進度條，展開後才顯示（決定 112 第 2 點）。
   - 每一頁送 1 個請求。Falcor 路徑放整頁片子的 id，一次讀 `current` 下面的 `runtime` 與 `bookmarkPosition`。做法和 `catalog.rs` 讀 `ITEM_FIELDS` 相同。不要每張卡片各送 1 個請求。
   - 用背景工作讀，排先畫出來，進度條在結果回來後補上。
   - 結果和展開卡片共用同一個快取（決定 112 第 2 點）。
   - 讀不到或失敗時，不畫進度條。log 印 1 行，不印片名。
3. 理由：網頁版的「繼續觀看」排一開始就有進度條。每頁 1 個請求的成本小。

### lead 決定 113：UX-STYLE 的換數值寬度與視窗大小（2026-12-17）

來源：`docs/requirements/ux-style.md` 的前提（sa，`a0596e2`）。

1. **換數值的寬度：** 先用 sa 暫定的 1568。數值放在 `src/theme.rs` 的 1 個常數，之後改只動 1 處。
   - 網頁版的實際切換寬度由 qa 補量（UX-OBS-3b）。只開頁面，不播放，不用租約。
   - 量法：內部寬度 1280、1366、1440、1536、1600、1680、1760 各量 1 次。每次記主打區高度、卡片寬度、排名稱字級、頂端列高度。
   - 數值在 2 個寬度之間跳變時，記下這 2 個寬度。數值隨寬度連續變化時，記「連續」。
   - 結果是「連續」時，sa 改成依寬度內插，不用切換寬度。
2. **設視窗大小的方法：** 新增環境變數 `OMNIPLAY_WINDOW_SIZE=<寬>x<高>`，單位是邏輯像素。
   - 套用在所有開視窗的地方（`browse`、播放器、`test-*` 指令）。現在都寫死 1280×720，改成讀 1 個共用函式。
   - 沒有設定時維持 1280×720。格式錯誤時不套用，log 印 1 行 `window size: invalid <值>`。
   - 第 1 格畫面時 log 印 1 行 `window inner=<寬>x<高> ppp=<pixels_per_point>`。驗收用這 1 行確認大小，不靠設定值。合成器沒有照設定的大小時，驗收看 log 的實際值。
   - `browse` 的最小寬度（`with_min_inner_size`）照舊。
3. **放在哪個任務：** 第 2 點併入 TD-UI-THEME。它是 UX-STYLE 所有子任務的前提，改動小，畫面不變。TD-UI-THEME 的派工時機照 pm 的順序，在 UX-CARD 合併後。

**決定 113 補充（2026-12-17）：換數值的寬度依 UX-OBS-3b**

來源：`docs/qa/UX-OBS-3.md` 的 UX-OBS-3b 節。

1. 不用單一的 1568。改成 3 個區間，邊界是內部寬度 1280 與 1600：

| 內部寬度 | 每排完整卡片數 | 左邊界 | 排名稱字級 |
|---|---|---|---|
| 1279 以下 | 4 | 36 | 18 |
| 1280～1599 | 5 | 48 | 24 |
| 1600 以上 | 6 | 60 | 24 |

2. 卡片寬度在區間內隨視窗寬度連續變化，寬高比固定 16:9。sa 用 qa 的 11 個寬度求出公式（左右邊界、卡片間距、排末露出的寬度），寫進 REQ。公式算出的寬度和 qa 的值相差不超過 ±2 px。
3. 頂端列高度固定 80，不分區間。
4. 主打區：這個設定檔的首頁沒有主打區，數值 [不確定]。REQ-UX-001 的主打區維持現在的版面，等下次觀察有主打區的設定檔。
5. omniplay 預設的視窗內部寬度是 1280，落在第 2 區間（每排 5 張）。
6. `src/theme.rs` 用 1 個表放這 3 個區間，不寫成散落的常數。
7. 區間表放在 UX-STYLE-HOME，不放 TD-UI-THEME。理由：TD-UI-THEME 只搬現有的常數，畫面不變。區間表會改變首頁的版面，屬於 UX-STYLE-HOME 的範圍。TD-UI-THEME 只加 `OMNIPLAY_WINDOW_SIZE`（決定 113 第 2 點）。

### lead 決定 114：網頁版不顯示的搜尋結果（2026-12-17）

來源：`docs/triage/DEF-NF-WEB-ORDER.md` 第 12 節。網頁版「love」的畫面不顯示回應的第 2 個（`81365135`），omniplay 會顯示。

1. 現在不另開任務。REQ-MSV-010 已達成，這個差異只有 1 筆。
2. 可能的原因：網頁版在用戶端過濾了這筆，例如種類、能不能播放、分級。原因 [不確定]。
3. 加進下次 Netflix 觀察的選做項目（`handoff/NF-OBS-NEXT-pm.md`）。只開搜尋，不播放：
   - 記錄這筆在回應中的種類（`__typename` 或 `summary.type`），與表示能不能播放的欄位名稱。只記名稱與布林值，不記片名。
   - 點開這筆的詳細頁，記錄網頁版的反應。
4. 觀察後確定是網頁版刻意過濾，而且 omniplay 能用同一個欄位判斷時，pm 再登錄缺陷。

### lead 決定 115：觸控板手指離開的時間點（REQ-UX-069，2026-12-17）

sa 的問題（`dccc0f0`）：觸控板能不能分出手指離開的時間點。

1. **可以，在 Wayland 上。** 合成器在手指離開觸控板時送 `wl_pointer.axis_stop`。winit 0.30.13 把它轉成 `TouchPhase::Ended`（`platform_impl/linux/wayland/seat/pointer/mod.rs` 182 行）。egui-winit 0.38 把 phase 放進 egui 的 `Event::MouseWheel`（`on_mouse_wheel`）。omniplay 跑在 Wayland（含 `tools/headless.sh` 的 KWin），可以用。
2. **限制：**
   - 滑鼠滾輪不一定送 `Ended`（winit 的註解）。滾輪不做慣性，照 REQ-UX-068。
   - 只有觸控板送的捲動有 `Started`、`Moved`、`Ended`。
3. **備援：** 最後 1 個 `Moved` 之後 100 ms 內沒有 `Ended`，就當成手指已經離開。log 寫明是哪一種（`ended` 或 `timeout`）。
4. **驗收：** headless 環境沒有真的觸控板。`NFVIEW_UI_SCRIPT` 加 1 個動作，送帶 phase 的捲動事件（`Point` 單位），用它驗收。實作時 designer 在 `docs/design/UX-FLICK-SCROLL.md` 寫事件序列。

### lead 決定 116：公開前改寫 git 歷史（使用者授權的 1 次例外，2026-12-17）

來源：使用者要直接公開 `wusung/omniplay` 並先去識別化，選了改寫歷史（選項 2），看過完整做法後說：「要改」。`handoff/USER-SCRUB-USERNAME.md` 補充 1、2。

1. **例外範圍：** AGENTS.md「禁止改寫歷史」與「只有 platform 可以 push」照舊。本決定只授權 1 次：platform 用 `git filter-repo` 改寫 `wusung/omniplay` 的所有分支與 tag，並強制 push。其他時候仍禁止。
2. **改寫的內容：**
   - 檔案內容：本機使用者名稱的絕對路徑換成 `~/`，真實姓名換成 `wusung`，gmail 換成 `wusung@users.noreply.github.com`。
   - commit 的作者與提交者：都改成 `wusung <wusung@users.noreply.github.com>`。
   - 不改其他內容。
3. **順序：**
   1. TD-SCRUB-USERNAME（issue #311）合併。
   2. 凍結：lead 停止派工，等還沒合併的 PR 合併或關閉。凍結開始時通知所有角色。
   3. platform 在新的 mirror clone 改寫。lead 掃描改寫結果（3 種字串、cookie、token、ESN、帳號 guid），0 筆後 platform 強制 push。
   4. ISSUE-SCRUB：swe 寫腳本，platform 執行，用 API 改掉 issue 與 PR 的內文和留言中的同 3 種字串（約 185 則）。
   5. 使用者向 GitHub Support 申請清除舊的 PR 參照（`refs/pull/*`）與快取的頁面，coordinator 協助。
   6. platform 重新 clone 主 tree，lead 重建 worktree，所有角色重新同步。不用 `reset --hard`。
   7. GitHub Support 處理完、lead 再掃描 1 次 0 筆後，coordinator 改成 public。之後做 PUB-REPO 的 Windows Actions。
4. **影響：** 所有 commit id 改變。文件中記錄的舊 commit id 不再對應，不回頭修改。
5. pm 登錄 HIST-REWRITE（platform）與 ISSUE-SCRUB（swe），排在 TD-SCRUB-USERNAME 之後。coordinator 在 AGENTS.md 註明本例外。

#### 決定 116 補充（platform 的 4 項問題，2026-12-17）

1. **`.pyc`：同意。** 用 `--path tools/hooks/__pycache__/ --invert-paths` 從所有歷史刪除這個目錄。這是唯一的刪除，其他內容照第 2 點。
2. **Claude 專案目錄名稱 `-home-<名稱>-`：** 換成 `-home-user-`。TD-SCRUB-USERNAME（#311）在 main 的寫法也用 `-home-user-`，lead 通知 swe-163。
3. **`GitHub <noreply@github.com>` 的提交者：** 也改成 `wusung <wusung@users.noreply.github.com>`。
4. **repo 已經是 public：** lead 已請 coordinator 向使用者確認後改回 private。改寫照原定順序，第 7 步才再改成 public。

#### 決定 116 補充 2（repo 維持公開，2026-12-17）

使用者說：「維持公開。」

1. 不改回 private。去識別化在公開的狀態下做。補充第 4 點作廢。
2. 順序不變，但盡快做完：TD-SCRUB-USERNAME 合併後馬上凍結與改寫，不等其他任務。
3. 第 7 步只剩：GitHub Support 處理完後，lead 再掃描 1 次，以及 PUB-REPO 的 Windows Actions。不再有「改成 public」這一步。

#### 決定 116 補充 3（只處理 commit，2026-12-17）

使用者說：「留言 不用處理。 處理 commits 就好」。

1. 第 3 項第 4 步（ISSUE-SCRUB）取消。issue 與 PR 的標題、內文、留言都不改。
2. 只做 git 歷史的改寫（HIST-REWRITE）與 TD-SCRUB-USERNAME。
3. 第 5 步（GitHub Support）只申請清除舊 commit 的 PR 參照（`refs/pull/*`）與快取的 commit 頁面，不申請清除留言的編輯紀錄。

#### 決定 116 補充 4（主 tree 沒 commit 的 handoff 檔，2026-12-17）

platform 回報：主 tree 有 21 個 `handoff/` 檔改了還沒 commit（多數是 2026-12-14 舊交接單的 Reply 區與 `closed-agents.md`），其中 19 個 PR #314 也有改，`git merge` 會停下。

1. 用 platform 提的選項 2：用已存的 patch 備份，`git restore` 這 21 個檔，合併 PR #314，再用 `git apply --3way` 加回改動，對這 21 個檔套用和 PR #314 相同的 3 種替換，最後 commit 成 1 個 commit：`handoff: commit pending Reply sections (scrubbed)`。
2. 這是決定 116 的一部分，lead 授權 platform 這 1 次 commit 別的角色的檔。理由：HIST-REWRITE 之後要重新 clone 主 tree，沒 commit 的內容會遺失，而且內容也要去識別化。
3. 執行前，platform 通知 pm、sa、qa、triage、coordinator 暫停寫 `handoff/`，完成後通知恢復。lead 也暫停寫 `handoff/closed-agents.md`。
4. `git apply --3way` 有衝突時停下，通知 lead，不要猜。

#### 決定 116 補充 5（凍結解除，2026-12-17）

platform 回報第 6 步完成：主 tree 與 `../wt/platform-merge` 都在 `c895a66`（新歷史），`cargo build --release --locked` 成功。lead 確認主 tree 的 `git log -1` 與 `origin/main` 相同。

1. 凍結解除。lead 恢復派工，pm、sa、qa、triage、platform 恢復寫 `handoff/` 與 commit。
2. 新的 worktree 一律從 `origin/main`（新歷史）建立。舊歷史的本機分支與 worktree 不再合併，不 push，保留不刪。
3. 新歷史的 commit id 和舊的不同。文件中已記錄的舊 commit id 不改，查詢時以 commit 訊息為準。
4. 第 5 步（GitHub Support）由使用者送出，不擋派工。PUB-REPO 照補充 2 的條件，等 Support 處理完、lead 再掃描 1 次 0 筆後派。

#### 決定 116 補充 6（未 push 的 commit 的作者，2026-12-17）

lead 的補充 5 的 commit 用了全域設定的身分（真實姓名與 gmail）。這個 commit 還沒 push。

1. coordinator 在主 tree 加 `git config --local` 的 wusung 身分。worktree 共用這個設定。
2. platform 用 `git rebase --exec 'git commit --amend --reset-author --no-edit' origin/main` 重設 2 個未 push 的 commit。結果：作者與提交者都是 wusung 的 noreply 地址，內容不變，已 push（main `1cdd2dc6`）。
3. 只能改還沒 push 的 commit。已 push 的歷史仍然禁止改寫。
4. platform 每次 push 前檢查 `git log origin/main..main --format='%an %ae'`，只能有 wusung。有其他身分時不 push，通知 lead。

#### 決定 116 補充 7（不申請 GitHub Support，2026-12-17）

使用者說：「不處理 github support」。

1. 第 5 步取消。不向 GitHub Support 申請。
2. 結果：舊 commit 仍可以從 PR 的 `refs/pull/*` 與快取的 commit 頁面打開。這些內容有本機使用者名稱與 gmail。使用者已知道這個結果。
3. PUB-REPO 的派工條件改成：lead 再掃描 1 次 0 筆。lead 已掃描 `origin/main`（`1cdd2dc6`）：使用者名稱、真實姓名、姓（整個詞）、gmail 帳號、`gmail.com`，在作者、提交者、commit 訊息、檔案內容中都是 0 筆，`c895a66` 之後的新 patch 也是 0 筆。條件已滿足。
4. PUB-REPO 的順序由 pm 排，有空出的名額時派。

#### 決定 116 補充 8（GitHub 文字不寫本機路徑，2026-12-17）

規則：

1. 送到 GitHub 的文字（`tools/issue.py` 的 `--body-file`、`gh` 的內文與留言）不寫 `/home/<名稱>/` 開頭的路徑，改寫成 `~/`。
2. 不寫 scratchpad 的完整路徑（`/tmp/claude-*`），只寫檔名，例如「截圖在 swe 的 scratchpad：wide.png」。
3. 送出前執行 `rg -c '/home/|/tmp/claude-' <內文檔>`，結果要是 0。
4. 2026-12-17 以前的 issue 與 PR 文字照使用者決定不處理（決定 116 補充 3）。
5. 根本的防止：`tools/issue.py` 送出前檢查內文，有這 2 種路徑時拒絕送出。lead 請 pm 登錄成任務 TD-ISSUE-PATH-GUARD。

#### 決定 116 補充 9（本機 tag 沒有換成新歷史，2026-12-17）

`v0.5.0-rc.1` 的報告列進 0.1.0～0.4.0 的任務。根因：第 6 步沒有更新主 tree 的本機 tag，`v0.4.0` 等 tag 還是舊歷史的物件，不是新歷史的祖先。`release.py` 的範圍算法本身沒錯。

1. platform 執行 `git fetch --force --tags origin`，本機 tag 改成和 remote 相同。只改本機，不 push。這是第 6 步漏做的部分。
2. DEF-RELEASE-RANGE（swe）：`release.py` 算範圍前檢查 base 是祖先，不是時停下；rc 報告等輸出不寫家目錄的完整路徑。
3. 本機的 release 分支也是舊歷史（`release/v0.1.0`～`v0.4.0`、`hotfix/v0.3.1`）。platform 確認和 origin 的差異只有改寫的文字與 `__pycache__` 後，用 `git switch -C` 換成 `origin/<分支>`。只改本機，不 push。完成後 `release.py status` 的 tip 都是新歷史。

### lead 決定 117：release 線的 pick 有非機械式衝突時（2026-12-18）

來源：DEF-NAVBAR-HIGHLIGHT（PR #341）pick 到 `release/v0.5.0` 時，`browse.rs`、`browse_home.rs` 有衝突，測試要改寫（release 線沒有 UX-STYLE-HOME 的改動）。

1. 不用 `release.py pick` 解這種衝突，也不交 platform 手動解。
2. 原任務的 swe 從 `origin/release/vX.Y.0` 建本機分支 `<TaskID>-<版本>`（例如 `DEF-NAVBAR-HIGHLIGHT-050`），用 `git cherry-pick -x <main 上的合併 commit>` 後解衝突，必要時改寫測試。只帶這個修正，不帶 release 線沒有的其他改動。
3. 分支不 push。swe 在 issue 留言 commit id、diff 統計與測試結果，通知 lead。
4. lead 開 review，審 `origin/release/vX.Y.0..<分支>` 的 diff。
5. review PASS 後，platform 在 release 線的 worktree 執行 `git merge --ff-only <分支>`，再用 `release.py rc` 出下一個 rc（由它 push 分支與 tag）。

### lead 決定 118：台灣用語轉換的詞對 log（使用者同意，2026-12-18）

使用者同意新增 1 個預設關閉的選項，開啟後列出這份字幕換掉的詞對與次數（不印整句字幕）。決定 101 的「log 不印字幕內容」改成：預設不印，使用者開啟時只印詞對。細節見 `handoff/USER-SUB-TWTERMS-PAIRS.md`。

### lead 決定 119：Netflix 預告按鈕的資料與路徑（2026-12-18）

依據：qa 的觀察 `docs/qa/NF-OBS-TRAILER.md`（NF-OBS-NEXT 第 18～20、22～26 項，3ef79cd5），REQ-UX-072 留給 lead 的 2 點。

1. **預告 id 的欄位：** 用網頁版詳細視窗資料的 `promoVideo.id`（GraphQL `DetailModal`／`MiniModalQuery` 的 `unifiedEntities[].promoVideo`）。omniplay 現有的詳細頁請求已經帶回這個欄位（Falcor 或 GraphQL 任一個）時用它，不加新的請求；沒有時，在現有的請求加這個欄位（不加新的請求種類）。swe 派工時先查，在 issue 寫明。
2. **加密與路徑：** 網頁版 3 種預告的 `<video>` 都沒有加密（`mediaKeys` false，`encrypted` 0 次），也沒有獨立的 license 請求。所以：
   - omniplay 取到的預告 manifest 與分段**都沒有**加密訊號時，照決定 59 補充 3、4，用 libav 在本程序解碼。不送 license 請求，不需要 release。
   - 有任何 1 個加密訊號時，照 REQ-UX-072 原文：走 CDM `DecryptAndDecodeFrame`，取 license，結束時先 release。不改用 libav，不另找不加密的串流（決定 54）。
   - 2 種情況的判斷都在 log 印 1 行（例如 `[trailer] clear` 或 `[trailer] encrypted`），不印 id。
3. **manifest 的請求：** 網頁版預告用的是沒有 `licensed` 的 `/playapi/cadmium/manifest/1`。它的本文格式（是不是 MSL、`viewableIds` 是不是預告 id）還沒有觀察 **[不確定]**。UX-TRAILER-BTN 派工前要補 1 項觀察：這個請求本文的鍵名（只記鍵名與 `viewableIds` 和 `promoVideo.id` 是否相同）。只用網頁版本身會送的請求種類（決定 74）。
4. **租約：** 不取 license 的情況不占 Netflix 的播放名額。qa 的帳號實測仍照規則用租約。
5. sa 依本決定改 REQ-UX-072（id 的欄位、沒有加密時的做法、log）。pm 把第 3 點的觀察加進 NF-OBS-NEXT，UX-TRAILER-BTN 的前提改成這項觀察完成。

### lead 決定 120：Pinot 快取在另 1 段指派（2026-12-18）

依據：qa 實測 `docs/qa/DEF-NF-PINOT-GATE.md`（f20cb8a3）與 NF-OBS-NEXT 第 33 項。原始 HTML 中，Pinot 快取在 `netflix.reactContext = …;` 之後的另 1 個 `<script>`，寫法是 `netflix.reactContext.models.graphql = JSON.parse(<字串>);`。設定檔選擇畫面的 HTML 也一樣。判斷 (A) 成立，(B) 不成立。修正任務由 pm 登錄（暫名 DEF-NF-PINOT-SPLIT，0.6.0）。

1. **讀法：** 解析完 `netflix.reactContext` 後，`/models/graphql` 不存在時，在 HTML 中找開頭是 `netflix.reactContext.models.graphql = JSON.parse(` 的 `<script>`。參數必須是 1 個 JS 字串字面值。用 `msl` 現有的 JS 字串反跳脫，再解析成 JSON，放到 `/models/graphql`，之後照原本的 `from_context` 讀。
2. **不改 `msl::react_context`：** 登入與 ESN 的路徑（`msl.rs` 的其他呼叫點）行為不變。新程式放在 `catalog_pinot`，必要時在 `msl` 加 1 個只讀的輔助函式。
3. **不執行 JS，不做猜測：** 只認第 1 點的固定寫法。寫法不同、字串不是字面值、解析失敗時，照現在的錯誤路徑（`cache outside reactContext`，改用 `loco`），不另外找其他 `<script>`。
4. **2 段都有時：** `netflix.reactContext` 內已有 `/models/graphql` 時用它，不讀第 2 段（瀏覽器的執行順序是後者覆蓋，但現在沒有觀察到 2 段都有，遇到時印 1 行 log 說明用了哪一段）。
5. **log：** 成功時印 1 行 `[catalog] pinot cache: read from models.graphql assignment`（不印值、id）。DEF-NF-PINOT-GATE 的診斷行保留。
6. **不需要選設定檔：** 修正後再讀 `/browse` 的流程不變。不新增請求種類，不點設定檔。
7. **驗收：** fixture `tests/fixtures/pinot/split-cache.html` 改成 qa 觀察到的寫法（`JSON.parse` 加字串，內容全部是假的），`from_context` 讀到假的排。qa 帳號實測照 DEF-NF-WEB-ORDER 第 5.1 節驗收 3 與 TD-NF-HOME-PINOT 驗收 6：log 沒有 `pinot failed`，首頁的排和網頁版比對。

### lead 決定 121：右鍵選單的腳本動作（2026-12-18）

依據：REQ-UX-073～076（UX-CONTEXT-MENU）留給 lead 的「右鍵的腳本動作名稱」。

1. **動作名稱：** `rtap=<x>,<y>`。在 `x`,`y` 移動游標、按下右鍵、放開右鍵，和現有的 `tap=<x>,<y>`（左鍵）同一種寫法。選片畫面（`browse`）與播放畫面（`test-play`）的 `NFVIEW_UI_SCRIPT` 都支援。
2. **2 次右鍵在雙擊時間內（REQ-UX-076 (7)）：** 用 2 個 `rtap=`，時間間隔小於雙擊時間。不另加動作。
3. **鍵盤開啟：** 選單鍵與 `Shift`+`F10` 用現有的 `key=` 動作，鍵名由 designer 照現有 `key=` 的寫法定，寫進設計文件與 `docs/usage.md`。
4. **點選單外面、失去焦點：** 用現有的 `tap=` 與視窗焦點的腳本動作。沒有失去焦點的動作時，designer 在設計文件寫明怎麼測，不另開任務。
5. `rtap=` 只在腳本中使用，不影響一般執行。

### lead 決定 122：Pinot 的 `FetchMoreSections` 回 `errors`（2026-12-18）

依據：qa 重做 TD-NF-HOME-PINOT 驗收 6（`docs/qa/TD-NF-HOME-PINOT.md`「驗收 6 重做」，bf9d1609）。快取讀到了（決定 120 生效），之後 omniplay 送的 `FetchMoreSections` 回應有 `errors`，種類 `graphql error`。網頁版同時的 12 次都成功。錯誤內容沒有記錄。

**和網頁版的差異（讀程式與 qa 的 (1) 節）：**

- (a) 網頁版送 29 個 `imageParamsFor*`。omniplay 只送搜尋請求有的 20 個，少 9 個（`fetch_more_body` 的註解寫明「沒有記錄值，不送」）。persisted query 的變數若是必填，少了會整個請求回錯誤。lead 判斷這是最可能的原因 **[不確定]**。
- (b) persisted query 的 `id` 與 `version` 是 2026-12-17 觀察的常數，網頁版改版時會失效。
- (c) `carouselPageSize`：omniplay 依用途送 13 或 45，網頁版是 13。

**做法：**

1. **qa 先補資料（不用租約）：** 從 TD-NF-HOME-PINOT 已有的 `requestWillBeSent` 原始資料（qa scratchpad，W1 與今天的重做），寫下 `FetchMoreSections` 的 `extensions.persistedQuery` 的 `id`、`version`，以及 29 個 `imageParamsFor*` 的完整值。這些是網頁程式的常數，不是帳號資料，可以 commit。沒有 `extensions` 的紀錄時，列進 NF-OBS-NEXT 下一次的租約。
2. **修正任務（pm 登錄為 DEF-NF-PINOT-FETCHMORE，條件式，0e9dd1c4；qa 補完第 1 點後派下一個空出的名額）：**
   - `graphql error` 時印 1 行結構診斷：`errors` 的數目，各錯誤的 `extensions` 中的分類鍵（例如 `classification`、`errorType`、`code`）與 `path`。不印 `message` 全文（可能含值），只在 `message` 符合「變數名稱」的固定樣式時印出變數名稱。
   - 照 qa 補的資料送 29 個 `imageParamsFor*`，`persistedQuery` 的 `id`、`version` 照最新的觀察。
   - `carouselPageSize` 的 45 保留（排的下一批），首頁第 1 次用 13（和網頁版相同）。
   - 不加請求種類，不加網頁版沒有的變數。
3. qa 帳號實測照 TD-NF-HOME-PINOT 驗收 6。仍失敗時，用第 2 點的診斷行決定下一步。

### lead 決定 123：`FetchMoreSections` 的 persisted query id（2026-12-18）

依據：qa `docs/qa/DEF-NF-PINOT-FETCHMORE.md`（驗收 6 PASS，NF-OBS-NEXT 第 34 項）。網頁版現在送的 `persistedQuery.id` 是 `23353d4c-804d-4494-8461-d534c2761004`，`version` 102。omniplay 的 `FETCH_MORE_ID` 是 2026-12-17 觀察的 `9c523c6d-…`。舊的 id 這次仍然成功。

1. **改成網頁版現在的值：** `FETCH_MORE_ID` 與 `docs/catalog/api.md` 2.1.3 改成 `23353d4c-…`，註解寫來源（qa 報告與日期）。理由：網頁版已經不送舊的 id，服務隨時可能停止接受。照網頁版的請求（決定 74）。
2. **不自動取 id：** 不從網頁的 JS 讀 id，不在失敗時換 id 重試。id 失效時，DEF-NF-PINOT-FETCHMORE 的 `pinot errors` 診斷行會顯示，再由 qa 觀察更新。
3. **順手修 PR #372 review N2：** `catalog_pinot` 的測試讀 qa 報告時，讀到下一個 `## ` 為止，不讀到檔尾。
4. **任務：** pm 登錄（小任務，條件式，隨當時的版號線），派下一個空出的 swe 名額。合併後不需要帳號實測：qa 下次有 Netflix 租約時順便看 `pinot errors` 是 0 行即可。

### lead 決定 124：Windows 移植開始，走路徑 B（2026-12-19）

使用者選擇排 Windows 移植（peer session 轉達，2026-12-19）。目標：Windows 版在 winni（Windows 11 10.0.26300，x86_64）上能選片並播放。winni 現在不裝只能印說明的 exe。

1. **路線：** 只走路徑 B（Media Foundation 加 PlayReady）。路徑 A 照決定 63 不做。T3-W 不做。
2. **順序：** 照 `docs/platforms/windows/research.md` 8.2 節。T3-P 通過前，不派需要大改程式碼的任務（決定 61）。
   1. T0：記錄 winni 支援的 DRM。不需要帳號，見 9 節。
   2. T1-E：記錄 Netflix 網頁版在 Edge 用的 DRM、解析度與 profiles。需要 Netflix 租約。
   3. lead 依 T1 的結果決定 L3、L4。
   4. `X1-windows-build`：建置。
   5. `X1-windows-mfprobe`：用 Microsoft 的公開測試內容做 T2。
   6. T3-P：送 1 次 license 請求。伺服器拒絕時，Windows 判定不可行，研究停止，不重試，不改身分。
   7. 通過後才做 `X1-windows-play`、`X1-windows-ui`。
3. **誰做 T0、T1-E：**
   - 版本與 GPU 型號：qa 經 `ssh winni` 用唯讀指令取得。
   - 在 Edge 開頁面的步驟：在 winni 使用者的桌面上執行，由使用者做。
   - qa 不操作 winni 使用者的桌面。
   - T1-E 由使用者在 Edge 自己登入 Netflix。登入狀態不從本機複製到 winni。T1-E 前，lead 照常發 Netflix 租約，以免和本機的播放重疊。
4. **硬界線不變：** 不偽造身分（REQ-XPL-025）。User-Agent 寫 Edge 與 Windows（L1）。profiles 只宣告路徑 B 實際支援而且 T1-E 記錄到的項目。
5. **分工：**
   - sa：把 8.2 節第 4～9 項寫成 REQ 與驗收條件。
   - pm：登錄任務並排版號，不擋 0.6.0。

### lead 決定 125：UX-TRAILER-BTN 的範圍與 manifest（2026-12-19）

依據：
- `docs/qa/NF-OBS-1219.md` 第 31 項：預告的 `POST /playapi/cadmium/manifest/1` 沒有 `licensed`。本文是一般的 JSON，不是 MSL。`params.viewableId` 和 `promoVideo.id` 相同。
- 決定 119。

1. **manifest：** 照網頁版送一般 JSON 的 manifest 請求。
   - 本文鍵名照觀察：`version`、`url`、`id`、`languages`、`params`、`common`。
   - `params` 用現有 manifest 程式碼的值。鍵名只用觀察到的。
   - `params.viewableId` 填 `promoVideo.id`。
   - 不加網頁版沒有送的鍵，不改成 MSL。
2. **項目：** 第 1 版只放 `promoVideo` 1 個項目。`supplementalVideosList` 的清單另外開任務。
3. **服務：**
   - 第 1 版只做 Netflix 與假資料。
   - Disney+ 的詳細頁不顯示預告區塊，另外開任務（REQ-UX-072 的 Disney+ 部分）。
4. **加密的驗收（REQ-UX-072 (3b)）：**
   - 用 `src/testcontent.rs` 的 Sintel（Widevine）當作有加密的假預告。
   - 沒有加密的假預告用 Sintel 以外的公開內容。沒有合適的內容時，在 issue 說明，由 lead 指定。
5. **檔案：**
   - 預告的取得與播放放在新模組 `src/trailer.rs`。
   - 詳細頁只加區塊的繪製與呼叫，以減少和 PR #380 的衝突。
   - #380 合併後，本分支 merge main，解衝突後再送審。

### lead 決定 126：預告的不加密播放路徑與 manifest 的未知鍵（2026-12-19）

依據：issue #387 中 swe-197 的調查。

1. **播放引擎加不加密的路徑（照決定 59 補充 3、4，決定 119）：**
   - 只有在 manifest 與 init segment 都沒有加密訊號時，才用 libav 解碼影片，不載入 CDM，不送 license。
   - 加密訊號包括：`tenc`、`pssh`、`encv`/`enca`、manifest 的 DRM header 或 `ContentProtection`。有任何 1 個時，走現有的 CDM 路徑，不改用 libav（決定 54）。
   - 解碼後的畫面與音訊只留在本程序記憶體（硬界線）。
   - 同意改 `src/engine.rs`、`src/nfsource.rs`（`Source` 加 1 個欄位）、`src/bin/omniplay/commands/browse.rs`（預告的 opener 接線）。
2. **沒有加密的測試內容：** 同意用 Shaka 公開測試內容 Angel One 的不加密版。有加密的測試內容用 Sintel。
3. **manifest 的未知鍵：** 預告 manifest 的 `url`、`common`、`uiContext`、`params` 的其他鍵名、查詢字串與回應格式，都要先觀察，不猜值。
   - 觀察前，PR 只做本文函式與鍵名清單的單元測試，Netflix 預告的請求先不送出（`detail trailer=yes` 的區塊照樣顯示，按下時印 `[ui] trailer end reason=error` 並回到詳細頁）。
   - 觀察後只改清單。

### lead 決定 127：預告 manifest 的值、Netflix 預設音軌、qa 的 challenge 紀錄（2026-12-19）

依據：`docs/qa/NF-OBS-1219.md` 第 2 次租約（abdc7754）。

1. **預告 manifest（UX-TRAILER-BTN）：** 照觀察到的網頁版格式送。
   - 上層 `url` 是 `manifest`。
   - `common`：
     - 有 `drmType`（`widevine`）與 `challenge`。
     - `challenge` 用未修改的 CDM 產生，和現有 licensed manifest 的做法相同。網頁版也這樣送。
     - manifest 與 init segment 都沒有加密訊號時，不送 license 請求。CDM session 關閉，影片用 libav 解碼（決定 126）。
     - 這是決定 126「不載入 CDM」的修正：只在產生 challenge 時用 CDM，不用 CDM 解碼。
   - `params`：
     - `manifestVersion` 用觀察到的 `v4`。
     - `isUIAutoPlay` 是 `false`。
     - `uiContext` 用觀察到的值。
     - 其他鍵用觀察到的鍵名。值用現有程式碼的值，現有程式碼沒有的用觀察到的值。
     - 觀察紀錄沒有值，現有程式碼也沒有的鍵，不送，並在 issue 列出。
   - 查詢字串的鍵名照觀察。`mainContentViewableId` 是正片的 id。
2. **Netflix 的預設音軌（NF-AUDIO-PREF）：**
   - 服務端依設定檔記住語言，並重排 manifest 的音軌順序，網頁版選第 1 條（第 29 項）。所以 omniplay 改成：照 manifest 的順序，選第 1 條不是 `ASSISTIVE` 的音軌，不再限定 `isNative`。
   - omniplay 不在本機記住語言。
   - omniplay 換音軌後服務端會不會記住，要看 omniplay 送的請求有沒有帶選擇：
     - swe 先查網頁版用哪個請求回報音軌的選擇。不清楚時列成觀察項目。
     - 只送網頁版本身會送的欄位（決定 74）。
3. **qa 的 challenge 紀錄：**
   - 經過：第 1 次讀取時，`common.challenge` 的值印到 qa 自己的工具輸出，也存進 scratchpad 的 1 個檔。
   - 判斷：
     - challenge 是 license 請求的內容，不是內容金鑰，也不是登入資料，所以不違反硬界線。
     - qa 已刪除那個檔。repo、GitHub、其他 pane 都沒有這個值。
     - 不再另外處理。
   - 規則：之後的觀察腳本，在寫入或印出前就過濾：
     - `challenge`、`licenseResponseBase64` 這類 license 內容的值。
     - cookie 的值。
     - token 的值。
     - 只留鍵名。
