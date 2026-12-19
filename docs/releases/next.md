**版本：** 0.6.0
**目標任務：** UX-STYLE-HOME UX-STYLE-PROFILE UX-SMOOTH-SCROLL UX-FLICK-SCROLL DEF-NAVBAR-HIGHLIGHT TD-NF-HOME-PINOT DEF-BACK-SHRINK TD-SUB-TWTERMS-LOG UX-ROW-PREFETCH DEF-NF-PINOT-NOCACHE DEF-NF-PINOT-GATE TD-LOADER-STALE DEF-NF-PINOT-FETCHMORE TD-NF-FETCHMORE-ID DEF-CARD-HOVER-JANK DEF-SEEK-SHRINK DEF-CARD-CLICK-THROUGH
**排除：** —

## v0.6.0 範圍

選片畫面、詳細頁、設定檔畫面的樣式照網頁版（USER-UX-STYLE），平滑捲動與撥動捲動，載入畫面。

- 派工順序：`handoff/ORDER-060-pm.md`。UX-STYLE-HOME（design-5）、UX-STYLE-PROFILE（design-6）在 0.5.0 切線前開始，切線後合併。
- UX-LOADING、UX-STYLE-DETAIL 改成條件式（pm，2026-12-18）：前提（第 11 項的使用者決定、DEF-EP-UNRELEASED）時間不確定，不擋切線。切線前合併時隨 0.6.0 出版。
- 切線時機：目標任務都合併後，等 v0.5.0 promote 再切。理由：qa 不同時驗收 2 條版號線的 rc。
- 條件式任務（pm，2026-12-17，從 0.5.0 線延續）：TD-AV-TRACE、UX-NAV-GENRE、UX-NAV-NEW、UX-NAV-LANG、UX-NOTIFY、UX-CARD-ART、TD-DSN-PROGRESS-HB、DSN-AUDIO-PREF、UX-LOADING、UX-STYLE-DETAIL、DEF-EP-UNRELEASED、UX-MYLIST-NF、UX-SKIP-NF、DSN-PROGRESS-READ、UX-CONTINUOUS-ROWS、UX-REMIND、UX-TRAILER-DSN、UX-TRAILER-LIST。有前提，不列進目標任務，不擋切線。完成時隨當時的版號線出版。
- 候補任務（pm，2026-12-19）：DEF-BROWSE-SIGTERM、NF-AUDIO-PREF。切線前合併並經 qa PASS 時移入目標任務；沒有時改 0.7.0。不擋切線。
- DEF-CARD-HOVER-JANK：候補，切線前 PR #382 review PASS（2026-12-19），改列進目標任務（照 TD-LOADER-STALE 的做法）。
- DEF-SEEK-SHRINK：候補，切線前 PR #384 review PASS（2026-12-19），改列進目標任務。qa 要用 Netflix 實測（lead 安排租約）。
- DEF-CARD-CLICK-THROUGH：候補，切線前 PR #386 review PASS（2026-12-19），改列進目標任務。
- UX-DETAIL-FILL（pm，2026-12-19）：0.7.0，不擋 0.6.0。從 UX-STYLE-DETAIL 拆出。
- 0.7.0（pm，2026-12-19，NF-OBS-1219 之後）：UX-DETAIL-FILL-NF、UX-DETAIL-COLLECTION 依賴 PR #380，0.6.0 切線後派；UX-TRAILER-BTN 從條件式改成 0.7.0，可以派工。
- Windows 移植（pm，2026-12-19，lead 決定 124）：不擋 0.6.0。X1-WIN-T0、X1-WIN-T1E、X1-WIN-T3P 是實測，不列版本。X1-windows-build、X1-windows-mfprobe 是 0.7.0 候補（T1-E 與 lead 的 L3、L4 決定之後才派）。X1-windows-play、X1-windows-ui 是條件式，T3-P 可行時才派。
- TD-NF-HOME-PINOT：條件式，前提在 0.6.0 切線前滿足（PR #351 review PASS，2026-12-18），改列進目標任務。qa 的帳號實測和 `handoff/NF-OBS-NEXT-pm.md` 第 18～27 項用同一次租約。 2026-12-18 qa 驗收 6 FAIL，pm 判定 Redo。修正 DEF-NF-PINOT-NOCACHE 等第 27 項的 (3)、(4)，前提在切線前滿足就進 0.6.0，不擋切線。 DEF-NF-PINOT-NOCACHE 列進目標任務（pm，2026-12-18）：PR #359 只做診斷；正式修正等 NF-OBS-NEXT 第 32 項，另登錄或再派時由 pm 定版本。 DEF-NF-PINOT-NOCACHE 實測 FAIL（`profile gate`），後續改由 DEF-NF-PINOT-GATE（0.6.0 目標任務）接續。 2026-12-18 DEF-NF-PINOT-GATE 合併後快取讀到了，但 `FetchMoreSections` 回 GraphQL 錯誤，TD-NF-HOME-PINOT 仍 Redo。後續是 DEF-NF-PINOT-FETCHMORE（條件式，lead 決定 122）。TD-NF-HOME-PINOT 是 Redo，不擋切線；來不及時 changelog 把 TD-NF-HOME-PINOT 寫在「未通過驗收，待重做」。
- TD-LOADER-STALE：條件式，切線前 PR #368 review PASS（2026-12-18），改列進目標任務（照 TD-NF-HOME-PINOT 的做法）。
- DEF-NF-PINOT-FETCHMORE：條件式，切線前 PR #372 review PASS（2026-12-18），改列進目標任務。
- TD-NF-FETCHMORE-ID：條件式，切線前 PR #377 review PASS（2026-12-18），改列進目標任務。
- 0.5.0 的修正：先進 main，再 pick 到 `release/v0.5.0`。照 lead 決定 48，登錄時同時列進 0.6.0 的目標任務。
- 切線條件：上方「目標任務」全部合併到 main。

## 已切線

| 版本 | 切線 | 任務 | 狀態 |
|---|---|---|---|
| 0.1.0 | `release/v0.1.0`，main `051611e` | G2-AUDIO G4-SUBS DEF-EXIT-SEGV DEF-CTRLC-UAF DEF-CDM-EARLY-DESTROY G3-VIDEO G3-SYNC G4-RENDER G4-FONTMEM G5 G5-FIX | 放棄，任務含在 v0.2.0（`docs/releases/abandoned.md`） |
| 0.2.0 | `release/v0.2.0` @ `bffb396` | G6-INDEX TD-AUDIO-STATS TD-UI-REPAINT G7-NET DEF-X11-FS-POS G7-NET2 TD-X11-FS-RAPID G6-SEEK G7-NET3 G6-UI G6-SEEK-FIX G6-UI-FIX G7-PLAY G7-SUBS G7-AV G7-SUBS-FIX | 正式版 `v0.2.0`（`0eea37a`，2026-12-14），https://github.com/wusung/netflix-player/releases/tag/v0.2.0 |
| 0.3.0 | `release/v0.3.0` @ `fff5da5` | B0 B1 B2 B-INJECT B3 B4 TD-AUDIO-SWITCH-GAP B3-PLAY TD-SWITCH-END DOC-USAGE G7-RETRY B4-WIRE DEF-SEEK-FROM DEF-CATALOG-SITE DOC-USAGE-2 B4-FIX DEF-NFVIEW-CTRLC2 DEF-BROWSE-CTRLC DEF-BRAND-TEXT TD-CLIPPY DEF-MEASURE TD-REGRESS DEF-FLAKY-ROW TD-LOADGATE DOC-MEASURE DOC-MEASURE-2 DEF-E123-MSG DEF-SEARCH DEF-SUB-BG DEF-RC2-SIGINT TD-SEEK-LATENCY TD-PSS-BUDGET | 正式版 `v0.3.0`（`fff5da5`，2026-12-15），https://github.com/wusung/omniplay/releases/tag/v0.3.0。v0.3.1（G6-SEEK-FIX2、TD-PSS-VULKAN）走 hotfix |
| 0.3.1 | `hotfix/v0.3.1`（從 `v0.3.0`） | G6-SEEK-FIX2 DEF-PLAY-BACK TD-PSS-VULKAN | 正式版 `v0.3.1`（`fa3da49`，同 v0.3.1-rc.1，2026-12-15），https://github.com/wusung/omniplay/releases/tag/v0.3.1 |
| 0.4.0 | `release/v0.4.0` @ `526e24b` | TD-RENAME-CRATE TD-MULTISRC TD-RENAME-CLI TD-ONEBIN-SPLIT TD-RENAME-DIRS TD-ONEBIN-TOOLS D0 M1 M2 M3 M4 M5 M6 P0 P1 P2 TD-P2-FLAKY TD-NF-PRF-STALE D1-HLS D1-LOGIN D1-CATALOG D1-PLAY DEF-DSN-MULTIMAP DEF-DSN-PROGRESS DEF-DSN-MULTIMOOF DEF-DSN-SHOWKIND DEF-SUB-MENU-SCROLL DEF-BRW-HWHEEL DEF-UX-NEXT-TRANSITION DOC-USAGE-NEXT DEF-POSTER-CACHE-PATH D1-PROFILE TD-DSN-KIDS TD-PSS-SIGTERM G6-SEEK-FIX2 DEF-RELEASE-LOG TD-PSS-VULKAN DEF-PLAY-URL DEF-PLAY-BACK TD-UI-PLAYER-SPLIT UX-BAR UX-NEXT DEF-CDM-CERT-BLOCK DEF-TEST-EXIT DEF-CDM-PRIVACY TD-DSN-PLAY-NITS DEF-DSN-LOGIN TD-BAR-REDRAW DEF-PLAY-URL-WS D1-LOGIN-BROWSER DEF-HOOK-SVC DEF-HOOK-BACKTICK D1-LOGIN-IDENTITY DEF-DSN-DEEPLINK DEF-DSN-MEDIA | 正式版 `v0.4.0`（`526e24b`，同 v0.4.0-rc.1，2026-12-17），https://github.com/wusung/omniplay/releases/tag/v0.4.0。promote 只檢查本列的任務（lead 決定 109，`release.py` 335d001）。DEF-CDM-PRIVACY 隨 D1-HLS（`072b4a4`）合併，rc 任務清單不單列 |
| 0.5.0 | `release/v0.5.0` @ main `0121c5a4` | DEF-DEBUG-SHOT-TEST TD-DSN-LOGIN-INPUT TD-NF-FINISH-WAIT DEF-SUB-MENU-CLOSE-POS DEF-BRW-VWHEEL DEF-SCRIPT-TAP-REPAINT DEF-RELOGIN-Q TD-MSV-LAZY Y-SABR Y-JSC Y-BGPROTO G6-SEEK-NFLOW TD-ONEBIN-RMSHELL UX-WINDRAG UX-PLAYFLOW TD-SUB-TWTERMS UX-NAV-BAR UX-NAV-DSN UX-NAV-BAR2 UX-NAV-MY UX-DETAILS UX-CARD UX-HOME UX-SKIP UX-MYLIST UX-SPEED DOC-USAGE-STILL DEF-DSN-PROGRESS-400 DEF-PLAY-END-MOVIE DEF-NF-WEB-ORDER-SEARCH DEF-NEXT-START-POS TD-UI-THEME DEF-DSN-EPNUM PLAY-VOLUME-REMEMBER UX-STYLE-PLAYER DEF-FAKE-SERVICES-WRITE PLAY-NEXT-AUDIO BRAND-ORBIT TD-SCRUB-USERNAME PLAY-BUFFER-BAR PUB-REPO DEF-NAVBAR-HIGHLIGHT DEF-BACK-SHRINK | `v0.5.0-rc.2`（2026-12-18，`docs/releases/v0.5.0-rc.2.md`，a5726faa）。rc.1 之後加入 DEF-NAVBAR-HIGHLIGHT（release 線的修正，lead 決定 117），promote 檢查 42 個任務。rc 報告的任務清單和本列不同（DEF-RELEASE-TASKMAP），以本列為準。驗收計畫 `handoff/RC-v0.5.0-pm.md` |

- promote 條件：rc 的每個任務都有寫明 `**版本：** <rc>` 的 qa 報告，backlog 狀態是 Done 或 Redo，changelog 有該版段落。main 上的 qa 報告不算。
- promote 順序：`release.py` 要求舊版號線先出正式版。
  - v0.1.0-rc.1 的任務清單只有 v0.1.0 的 11 項。v0.2.0-rc.1 的任務清單「相對 開始」，也含 v0.1.0 的 11 項（lead 決定 46）。
  - pm 計畫：先出 v0.1.0，再出 v0.2.0。v0.1.0 出正式版後，v0.2.0 的下一個 rc 只列 v0.2.0 的 16 項，qa 不必對 v0.2.0 rc 重測 v0.1.0 的 11 項。
  - `nfview-rc` 已改指 v0.2.0-rc.1。v0.1.0-rc.1 的執行檔在 `~/.local/opt/nfplay/v0.1.0-rc.1/`（`nfview`、`nfplay`）。
- 修正先進 main，再由 platform 用 `release.py pick` 送進對應的 release 分支。
- DEF-SEEK-FROM（pm 登錄，目標 0.2.0）：`test-seek` 結果行 `from=-`，影響 G6-SEEK 條件 2 的量測。修正進 main 後 pick 到 release/v0.2.0。它的合併 commit 在 main 的 first-parent 鏈上，所以也列進 v0.3.0 目標任務（lead 決定 48）。
- 規則（lead 決定 48）：目標是已切線版本的修正時，pm 登錄時同時列進下一版的目標任務。
- v0.1.0 範圍：用 `nfview test-play` 在 GUI 播放 Sintel：影音同步、字幕、控制列。不含切換音軌與跳 10 秒。
- v0.2.0 範圍：任意位置跳轉、切換音軌（REQ-PLAY-060、061，用 Angel One 驗收）、接 Netflix 播放（`nfview play`）、字幕預先下載限制、elst 與 AAC priming 對齊、第二次效能量測（REQ-PLAY-101）。E123 只顯示訊息後結束（REQ-PLAY-080），「重試」按鈕在 0.3.0。
- v0.2.0 的 G7-PLAY qa Netflix 驗收含：DEF-EXIT-SEGV 條件 2、DEF-CTRLC-UAF 條件 1 與 2（Netflix 部分）、Q-VTT-TSMAP，以及 G7-AV 的 REQ-PLAY-101 與 fragment 數、PSS 量測。同一張租約，最多 10 次 license。

### v0.5.0 的範圍與備註

UX 照服務網頁版（REQ-UX-052、lead 決定 96）、頂端列的頁面、字幕台灣用語、YouTube（Y-JSC、Y-SABR、Y-BGPROTO）。

- 任務說明（原「後續版號線」0.5.0 列）：TD-ONEBIN-RMSHELL（移除 `nfplay` 相容外殼）、G6-SEEK-NFLOW（Netflix 跳轉用低解析度軌）、DEF-DSN-PROGRESS-400（Disney+ 進度回報的信封批次，取代已取消的 DEF-DSN-PROGRESS-BODY）。UX-DETAILS、UX-WINDRAG、UX-PLAYFLOW、UX-CARD、UX-CARD-ART、UX-NAV-BAR、UX-NAV-DSN、UX-NAV-GENRE、UX-NAV-MY、UX-NAV-NEW、UX-NOTIFY、UX-NAV-LANG、TD-SUB-TWTERMS、DEF-BRW-VWHEEL、DEF-SUB-MENU-CLOSE-POS、DEF-RELOGIN-Q、DEF-SCRIPT-TAP-REPAINT、TD-AV-TRACE、TD-MSV-LAZY、TD-DSN-LOGIN-INPUT、UX-HOME、UX-SKIP、UX-POSTPLAY、UX-MYLIST、UX-SPEED（UX-FLOW，lead 決定 74）。Y-JSC、Y-SABR、Y-BGPROTO（YouTube）。DEF-DEBUG-SHOT-TEST（debug profile 的 UI 測試）。TD-NF-FINISH-WAIT（Netflix 結束時不擋視窗關閉）。其他任務等使用者回覆訂閱的服務後，pm 排序並登錄
- 0.4.0 切線前 review PASS 的任務，切線後由 platform 依佇列合併。UX-NAV-DSN（#261）在 UX-NAV-BAR（#257）之後，DEF-SUB-MENU-CLOSE-POS 在 TD-SUB-TWTERMS（#255）之後。
- UX-NAV（拆成子任務，Done）與 UX-FLOW（總覽）不列進目標任務。研究與觀察任務（R-*、UX-OBS-*）不列進任何版本。
- 條件式任務（切線時延續到 0.6.0 線，lead 決定 107 第 3 項，pm 2026-12-17）：TD-AV-TRACE、UX-NAV-GENRE、UX-NAV-NEW、UX-NAV-LANG、UX-NOTIFY、UX-CARD-ART、TD-NF-HOME-PINOT、TD-DSN-PROGRESS-HB、DSN-AUDIO-PREF、DEF-EP-UNRELEASED、UX-MYLIST-NF、UX-SKIP-NF。有前提（UX-OBS-2 的觀察、帳號、量測），不列進目標任務，不擋切線。完成時隨當時的版號線出版。
- 切線條件：上方「目標任務」全部合併到 main。
- Netflix 實測需要 qa 申請租約（`handoff/NETFLIX-SESSION.md`）。

### v0.4.0 的範圍與備註

多服務：Disney+ 播放、兩個服務合併的選片畫面、Netflix 設定檔選擇（使用者要求，2026-12-14）。改名為 omniplay，nfplay 併入單一執行檔（TD-RENAME、TD-ONEBIN）。

- 合併順序：TD-RENAME-CRATE 第 1 個合併（lead 決定 58）。之後是 D0、P0、X0 各研究、X1-macos-buildprobe（PR #119 在 PR #111 之後）。
- TD-MULTISRC、D1-HLS 在 TD-RENAME-CRATE 合併後才派。
- D1 拆分暫定，T1、T2 實測後 lead 定案（lead 決定 59）。
- TD-ONEBIN-RMSHELL 在 0.5.0（移除 `nfplay`、`nfview` 相容外殼）。
- TD-PSS-SIGTERM 低優先，排在其他任務之後。
- 研究任務（X0-*、X1-*、R-*）不列進任何版本的目標任務，platform 用 `--force` 合併（lead 決定 69）。理由：只有文件，不影響執行檔；列進版本會讓 promote 多出不需要的 qa 報告。
- DEF-RELEASE-LOG（PR #84）：license 釋放的 log 字串，0.4.0 的修正。排在 TD-MULTISRC（PR #122）之前合併（lead 決定 69）。
- G6-SEEK-FIX2：v0.3.1 的修正，合併到 main 就在 0.4.0（lead 決定 48）。
- 切線條件：上方「目標任務」全部合併到 main。
- Netflix 實測需要 qa 申請租約（`handoff/NETFLIX-SESSION.md`）。

### v0.3.0 的範圍與備註

瀏覽：首頁清單、詳細頁、選集、搜尋、海報快取、從瀏覽頁進入播放、觀看進度回報。另含 E123「重試」按鈕（REQ-PLAY-085）與切換音軌不停頓（TD-AUDIO-SWITCH-GAP）。

- 合併順序（lead 決定 43、45）：B0 → B1 → B2 → B-INJECT → B3。B0 已合併（1c6be4f）。
- B3-PLAY（issue #32）：同一個視窗內完成「瀏覽 → 播放 → 回到詳細頁」。依賴 B3。
- G7-RETRY（REQ-PLAY-085）：等 B3-PLAY 做出可嵌入的 Player 後派工，和 B3-PLAY 一起設計 E123 後的畫面，一起用 Netflix 實測（pm 決定，`handoff/KICKOFF-pm.md`）。
- B4（issue #37）只做協定模組。接到播放路徑的部分是 B4-WIRE，等 B3-PLAY 與 TD-AUDIO-SWITCH-GAP 合併後派工。REQ-BRW-023、050～052、070 在 B4-WIRE 驗收。B4-WIRE review N4（片尾後重播不送回報）、N5（單集 bookmark 過看完門檻時從頭播）由 B4-FIX 處理，B4-WIRE 合併後派（pm 決定）。
- TD-AUDIO-SWITCH-GAP（issue #36）：切換音軌時時鐘連續，`EventReport` 加 `gap_ms`。review N1（切換目標在片尾之後時切換不會完成）由 TD-SWITCH-END（issue #40）處理。
- DOC-USAGE：使用說明 `docs/usage.md`，只有文件，0.3.0 出版時給使用者看（pm 排入）。DOC-USAGE-2 在 G7-RETRY、B4-WIRE 合併後補重試與繼續觀看。
- DEF-CATALOG-SITE（issue #50，triage 調查中）：真實帳號的 `catalog home` 失敗，擋住 B1、B2、B3、B3-PLAY 的真實帳號驗收。瀏覽是 0.3.0 的主要範圍，所以列進目標任務。
- TD-PSS-BUDGET、TD-SEEK-LATENCY：研究文件（`docs/perf/`），PSS 接近 300 MiB 上限、fragment 開頭跳轉超過 1000 ms，先查清楚組成（pm 排入）。
- DEF-NFVIEW-CTRLC2：nfview release 期間的 Ctrl-C 只印提示，release 完成後才結束，避免連按 2 次占住名額（pm 決定，回覆 lead 決定 49）。
- DEF-BROWSE-CTRLC：browse「準備播放…」時的連按 Ctrl-C，同 DEF-NFVIEW-CTRLC2。DEF-BRAND-TEXT：畫面上的錯誤訊息不寫「Netflix」（REQ-BRW-072）（pm 決定）。
- TD-CLIPPY：清掉既有的 clippy 警告，不改行為（pm 排入）。
- DEF-MEASURE：`tools/measure.sh` 在程序中途結束時算出負值，低負載效能量測前先修（pm 登錄）。
- TD-REGRESS：回歸測試腳本 `tools/regress.sh`，取代每份報告手動跑 3 個指令、手動比對（pm 排入）。
- DEF-FLAKY-ROW：`browse` 單元測試在高負載偶發失敗，讓合併檢查不可靠（pm 登錄）。
- TD-LOADGATE：低負載量測工具 `tools/lowload.sh`，讓等低負載的量測（G6-SEEK、B3-PLAY、DEF-MEASURE）可以自動在低負載執行（pm 排入）。
- DOC-MEASURE：把量測工具用法與判定規則整理成 qa 與 platform 共用的 1 份文件（pm 排入）。
- DOC-MEASURE-2：把 lead 決定 53 寫進 `docs/workflow/measure.md`，修正 `regress.sh` 的 REQ 編號（pm 登錄）。
- DEF-E123-MSG：E123 訊息的動作改成指向「重試」按鈕（pm 判定）。
- G6-SEEK-FIX2：移出 0.3.0，改列 v0.3.1 與 0.4.0（pm 決定，2026-12-14）。理由見 `handoff/KICKOFF-pm.md`。
- DEF-SUB-BG：字幕背景預設全透明，可用命令列參數與環境變數調整（使用者要求的需求變更，凍結的例外）。
- DEF-RC2-SIGINT：nfplay 播放中收到 SIGINT 時 license 沒有釋放（v0.2.0 的缺陷，pick 到 `release/v0.2.0` 出 rc.3，lead 決定 48）。
- GitHub repo 改名（`wusung/netflix-player` 改成 `wusung/omniplay`）：coordinator 已完成（2026-12-14）。舊網址由 GitHub 自動轉址。`gh` 指令用 `-R wusung/omniplay`。release 附檔名稱 v0.3.0 起是 `omniplay-<tag>-x86_64-linux.tar.gz`，由 platform 改（lead 決定 67）。其他 `netflix-player` 字樣在 TD-ONEBIN-TOOLS 處理。
- DEF-SEARCH：真實帳號搜尋全部沒有結果、影集只有 1 季（B1、B3 的缺陷，triage 查根因）。
- 範圍凍結（pm，2026-12-14）：0.3.0 不再加新任務。剩下的任務合併後就切線。新任務排進下一版。 例外：0.3.0 任務的缺陷仍列進 0.3.0。
- Netflix 實測需要 qa 申請租約（`handoff/NETFLIX-SESSION.md`）。B3-PLAY、G7-RETRY、B4-WIRE 的 Netflix 驗收儘量排在同一張租約內。

#### 派工順序

```
B0 ─> B1 ─> B2 ─> B-INJECT ─> B3 ─> B3-PLAY ─┬─> G7-RETRY
                                             │
B4（協定）────────────────────────────────────┼─> B4-WIRE
TD-AUDIO-SWITCH-GAP ─────────────────────────┘
```

## 後續版號線

| 版本 | 範圍 | 任務 |
|---|---|---|
| 0.7.0 以後 | 依 `docs/multiservice/roadmap.md` 階段 2 起的順序，每個服務先做研究任務 | 其他任務等使用者回覆訂閱的服務後，pm 排序並登錄 |
| 1.0.0 | 待定 | 0.3.0 驗收後決定 |

- 瀏覽排在 0.3.0，不直接用 1.0.0。B0 研究可能判定部分功能不可行。1.0.0 等 0.3.0 驗收後再決定。
- 每條版號線切線後，pm 把 `**版本：**` 改成下一個 MINOR，並更新 `**目標任務：**`。
