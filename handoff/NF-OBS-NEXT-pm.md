# pm：下一次 qa 的 Netflix 觀察要順便做的項目（2026-12-17）

下一次 qa 用 Netflix 帳號時（例如 0.5.0 rc 的 Netflix 段），順便做下面的項目。不另發租約。lead 安排時照這張表。

## 只開網頁，不播放

| # | 項目 | 來源 | 結果給誰 |
|---|---|---|---|
| 1 | 展開卡片的鈴鐺按鈕：用途與出現條件 | `handoff/USER-UX-HOVERCARD.md` lead 意見第 3 點 | sa（REQ-UX-004） |
| 2 | 展開卡片放大後的寬、高與位置，排的兩端怎麼處理 | 同上 | sa（REQ-UX-004、REQ-STY-005） |
| 3 | 沒有進度的片子，展開卡片顯示什麼 | 同上 | sa（REQ-UX-004） |
| 4 | 「本日台灣 Top 10」排：排的 `context` 與畫面上有沒有大的排名數字 | `handoff/USER-UX-HOMEDIFF.md` 第 7 項 | sa（REQ-UX-005），lead |
| 5 | 季選單的樣式與內容（用有 2 季以上的影集） | lead 決定 110 第 4 點、REQ-STY-007 | sa（REQ-UX-013、023） |
| 8 | 詳細頁集清單的列：相鄰 2 列之間有沒有分隔線。記錄每列的 `border-top`、`border-bottom`（粗細、顏色）或分隔元素的高度與顏色。1 季與多季的影集各記 1 部 | lead（USER-UX-DETAILDIFF 新項目 1，UX-OBS-3 沒有紀錄） | sa，寫進 REQ-STY-007 |
| 9 | 捲動的動畫時間：排的箭頭滑動 1 頁的時間、直向滾輪 1 格的捲動時間 | REQ-UX-068（UX-SMOOTH-SCROLL） | sa、designer（REQ-UX-068 的暫定值） |
| 12 | 還沒上線的集：網頁版詳細頁的選集清單怎麼顯示（顏色或透明度、上線日期的文字格式、能不能點選，點選時的反應）。集資料回應中 `availability` 的欄位名稱與型別。只記數值、欄位名稱與文字格式，不截圖，不點還沒上線的集。細項 12a～12f 照 `handoff/UX-UNRELEASED-sa.md`。12e 是 DEF-EP-UNRELEASED 的派工前提，先做 | `handoff/USER-UX-UNRELEASED.md`、REQ-UX-071（DEF-EP-UNRELEASED） | sa，lead |
| 13 | 同第 12 項，改用 Disney+ 網頁版：有沒有還沒上線的集，用哪個欄位判斷。用 Disney+ 帳號，不用 Netflix 租約，可以另外做 | 同上 | sa，lead |
| 17 | 展開卡片的 HD 標記：資料來自哪個請求（Falcor 的 `delivery`、GraphQL 的某個欄位，或展開時另外的請求），記錄請求的種類與欄位名稱、型別。不記值 | `wt/lead-build/hd-badge-sa.md`（REQ-STY-005） | lead，sa。找到來源後 pm 另開任務；要另加請求時由 lead 決定 |
| 27 | 首頁 Pinot 請求的結構（O6）：(1) `FetchMoreSections` 請求的 `variables` 全文，含 `imageParamsFor*` 的名稱與值。(2) 回應中 1 個區塊的結構：欄位名稱與 `__typename`，加上 cursor、`pageInfo`、`loggingData` 的欄位名稱。(3) `/browse` 內嵌快取中 1 個 `sections` 的鍵名，與 1 個 edge 的欄位名稱。(4) 「我的清單」排用區塊的哪個欄位或 listener 辨認。只記欄位名稱、數值常數與 `__typename`。`variables` 中有帳號 id 或 token 時，只記鍵名。2026-12-18 (4) 已做（`docs/qa/DEF-NF-PINOT-NOCACHE.md`）：型別欄位分不出「我的清單」排。第 27 項全部做完 | `wt/lead-build/pinot-o6-pm.md`（TD-NF-HOME-PINOT，issue #350） | lead，swe。結果和 swe 的推測不符時，pm 另登錄小任務。2026-12-18 qa 做了 (1)、(2)（`docs/qa/TD-NF-HOME-PINOT.md`），(3)、(4) 還沒做，是 DEF-NF-PINOT-NOCACHE 的前提。(3) 也比對帶參數的鍵名（例如 `sections(...)`） |
| 28 | Disney+ 的觀看進度（依 R-DSN-PROGRESS 縮小成 O1～O6）：請求與欄位已從開源程式找到，這項只確認欄位存在與意思。細項、要確認的事與預期值照 `docs/disney/research-progress.md` 第 5 節（PR #357）。O1～O4 不播放：O1 詳細頁 `getPage` 的 `actions[]`，O2 `containers[]` 的 `episodes` 容器，O3 集清單的 `getSeason` 與 `getUserState`，O4 首頁「繼續觀看」排的 `getSet`。O5、O6 要播放：從「繼續觀看」卡片播 1 次，30 秒內停止，確認 `mediaPayload` 的 `playhead` 與 `getUpNext`。lead 決定做 O5、O6，和第 21、30 項同一次 Disney+ 租約，播放只做 1 次，和第 30 項共用。只記端點名稱、欄位名稱、型別與「相同或不同」，不記值、片名、id。帳號中沒有看過一部分的影集時，先用 Disney+ 租約播 1 部 1 分鐘，再做 O1～O4 | `handoff/USER-DSN-PROGRESS-READ.md`、`wt/lead-build/dsnprog-obs-pm.md`（DSN-PROGRESS-READ） | sa（寫 REQ），lead。O1～O4 是 DSN-PROGRESS-READ 的派工前提 |
| 32 | Netflix 設定檔選擇畫面與點設定檔的請求：(1) 選擇畫面的 `reactContext.models` 鍵名，與畫面上選擇畫面元素的 class 名稱（確認 PR #359 的判斷字串）。(2) 點設定檔時送的請求：CDP `Network.requestWillBeSent` 只記方法、路徑與 `operationName`，不記 header 與參數值。(3) 這個請求的回應有沒有 `Set-Cookie`，只記有沒有與 cookie 名稱，不記值。不播放，用下一次 Netflix 租約。點設定檔時選 omniplay 用的同一個設定檔。2026-12-18 已做（`docs/qa/DEF-NF-PINOT-NOCACHE.md`，63890533） | `wt/lead-build/pinot-gate-obs-pm.md`（DEF-NF-PINOT-NOCACHE，issue #354） | lead（決定修正的做法） |
| 33 | Netflix `/browse` 原始 HTML 中 Pinot 快取的位置：包含 `ROOT_QUERY` 的 `<script>` 開頭 80 個字元。只保留識別字與符號，字串值換成 `…`。用 CDP `Network.getResponseBody` 讀，HTML 不存檔。不播放，下一次 Netflix 租約。同一次租約，qa 也用 DEF-NF-PINOT-GATE 合併後的執行檔跑 `catalog home`，記錄它印的結構行。2026-12-18 已做（`docs/qa/DEF-NF-PINOT-GATE.md`）：(A) 成立 | `wt/lead-build/pinot-gate-next.md`（DEF-NF-PINOT-GATE） | lead（判斷 A 或 B，定修正做法） |
| 34 | Netflix `FetchMoreSections` 的 `extensions`：鍵名，與 `persistedQuery` 的 `id`、`version`（網頁程式的常數，可以記值）。另記請求本文有沒有 `query` 欄位（只記有或沒有）。用 CDP `Network.requestWillBeSent` 讀 `postData`。不記 `pageId`、cursor 與 header。不播放，下一次 Netflix 租約。2026-12-18 已做（`docs/qa/DEF-NF-PINOT-FETCHMORE.md`）：網頁版的 `id` 已換新值，version 相同 | qa `docs/qa/TD-NF-HOME-PINOT.md`「DEF-NF-PINOT-FETCHMORE：網頁版 `FetchMoreSections` 的常數」（42889484），lead 決定 122 | lead，swe（DEF-NF-PINOT-FETCHMORE） |
| 35 | Netflix 首頁排的順序（DEF-NF-PINOT-ORDER）：開首頁 1 次，捲動前讀。(1) 快取 `ROOT_QUERY` → `pinotBrowsePage(...)` → `sections(...)` 的 `edges` 前 5 個區塊：`__typename`、`displayString`、`node` 的 key 名稱（刪掉參數）。(2) 同一次載入，畫面上前 5 排的名稱。(3) 開頁到畫面出現的 GraphQL `operationName` 清單（依時間），每個記回應有沒有含 `sections` 的路徑。(4) 有讀區塊的查詢時，它的回應前 5 個區塊的 `__typename` 與 `displayString`。(5) 重開首頁 1 次，重做 (1)、(2)。細項與判讀表照 `docs/triage/DEF-NF-PINOT-ORDER.md` 第 4 節。不記 id、cursor、URL、cookie。不播放，不用 omniplay，下一次 Netflix 租約 | `docs/triage/DEF-NF-PINOT-ORDER.md` 第 4 節 | lead（決定修正），triage |
| 36 | Netflix 詳細頁的分級原因：分級旁的原因文字（例如「成癮物質」）在詳細頁的哪個回應、哪個欄位（只記 `__typename` 與欄位名稱，不記值）。沒有欄位時記「沒有」。不用播放 | `wt/lead-build/USER-DETAIL-FILL.md`（lead，2026-12-19） 第 6 項 | sa，lead（UX-DETAIL-FILL：有欄位才做） |
| 37 | Netflix 詳細頁的「高畫質」標記：資料在哪個回應、哪個欄位（只記欄位名稱）。另記同一頁的年份與「迷你影集」文字的欄位名稱。沒有欄位時記「沒有」。不用播放 | `wt/lead-build/USER-DETAIL-FILL.md`（lead，2026-12-19） 第 5 項，`docs/requirements/ux-style.md` 的 HD 資料來源 | sa，lead（UX-DETAIL-FILL：有欄位才做） |
| 38 | Netflix 詳細頁的鈴鐺按鈕：哪些片會顯示（還沒上線的片、已上線的片各看 1 部）、在按鈕列的位置。按 1 次再按 1 次還原，記錄送出的請求：網址路徑、`operationName`、本文的鍵名（不記值與 id）。和第 1 項一起做 | `wt/lead-build/USER-DETAIL-FILL.md`（lead，2026-12-19） 第 3 項 | sa，lead（鈴鐺另開任務，不在 UX-DETAIL-FILL） |
| 39 | Netflix 展開卡片與詳細頁的目前這一集：集名和集數重複時（例如集名就是「第 1 集」），網頁版怎麼顯示（照原樣重複、省略集名，或其他）。各記 1 部片的顯示文字格式，不記片名。沒有這種片時記「沒有找到」。triage 的步驟（`docs/triage/DEF-CARD-HOVER-JANK.md` 第 5 節）：(1) 找 1 部集名是「第 N 集」的影集，在「繼續觀看」排展開它的卡片，記下集名那 1 行；(2) 開同一部的詳細頁，記下集數清單中這 1 集的顯示文字。觀察後 sa 在 REQ-UX-006 補規則，觀察前不改程式。不用播放 | `wt/lead-build/triage-card-hover.md`（lead，2026-12-19）第 3 項，triage 第 5 節 | sa（REQ-UX-006），lead（DEF-CARD-HOVER-JANK 次要項） |
| 40 | Netflix 詳細頁的「《<系列名>》選集」與「更多類似內容」：電影與影集各開 1 部有選集的片。記錄 2 個區塊的位置與順序、每張卡片顯示的文字種類（集數、長度、年份等，不記片名）。資料在哪個回應：`operationName`、`__typename`、欄位名稱（不記值與 id）。開詳細頁時有沒有多送請求。沒有選集的片記「沒有這個區塊」。sa 補充（`handoff/DETAIL-MOVIE-sa.md`）：影集要看 1 部屬於系列的影集；選集的卡片多時是橫排捲動還是格狀排列；點選集的卡片開哪個畫面、送出哪些請求。不用播放 | `wt/lead-build/USER-DETAIL-MOVIE.md`（lead，2026-12-19） 第 2 項 | sa（REQ-UX-012），lead（UX-DETAIL-COLLECTION） |
| 41 | Netflix 詳細頁演員後面的「更多」連結：點了之後的行為（展開清單、捲到下方的區塊、開新頁或其他），會不會送請求（`operationName` 與本文鍵名）。另記右欄列幾位演員後才接「更多」（sa 補充）。不用播放 | `wt/lead-build/USER-DETAIL-MOVIE.md`（lead，2026-12-19） 第 1 項 | sa，lead（UX-DETAIL-COLLECTION） |
| 42 | Netflix 網頁版的 `GET /browse`：開首頁 1 次，從 `Network.requestWillBeSent` 與 `requestWillBeSentExtraInfo` 記 URL 的參數名稱、header 名稱（12 個 header 記值，清單見 6.3 節）、`cookie` 的名稱（只記名稱，依字母排序）、有沒有轉址（狀態碼與次數）。不記 cookie 的值、id、URL 中的 id。不播放 | `docs/triage/DEF-NF-PINOT-ORDER.md` 6.3 節第 1 項（triage，2026-12-19） | triage（DEF-NF-PINOT-ORDER，判讀照 6.3 節的表） |
| 43 | UA 的試驗（和第 29 項同一次租約）：只在測試瀏覽器（CDP 9336），同一個測試瀏覽器用 CDP `Network.setUserAgentOverride` 把 UA 設成 omniplay 的值（6.2 節），重開首頁，記快取的前 5 個區塊與畫面的前 5 排（記法同第 35 項）。做完一定要把 UA 改回原值，再開 1 次首頁，記同樣的項目。不播放 | `docs/triage/DEF-NF-PINOT-ORDER.md` 6.3 節第 2 項（triage，2026-12-19） | triage（DEF-NF-PINOT-ORDER，判讀照 6.3 節的表） |
| 44 | 同時比對：在第 43 項的前後 5 分鐘內，用 omniplay 讀 1 次首頁（指令同 2026-12-18 的 O1），記前 5 排的名稱與第 1 排的 `context`。和第 42、43 項用同一次租約 | `docs/triage/DEF-NF-PINOT-ORDER.md` 6.3 節第 3 項（triage，2026-12-19） | triage（DEF-NF-PINOT-ORDER，判讀照 6.3 節的表） |

## 選做（只開搜尋，不播放）

| # | 項目 | 來源 | 結果給誰 |
|---|---|---|---|
| 7 | 搜尋「love」時網頁版不顯示的 `81365135`：記錄它在回應中的種類（`__typename` 或 `summary.type`）與可播放相關的欄位名稱，只記名稱與布林值，不記片名。點開它的詳細頁，記錄網頁版的反應 | lead 決定 114 | lead。確定是刻意過濾，而且 omniplay 能用同一個欄位判斷時，pm 登錄缺陷 |

## 要播放（rc 的 Netflix 段）

| # | 項目 | 來源 |
|---|---|---|
| 6 | DEF-NEXT-START-POS 驗收 4：自動換集後從 `seamlessStart` 開始 | `docs/triage/DEF-NEXT-START-POS.md` 6.3 節 |
| 10 | O-PP2：網頁版 `postplay` 的 Falcor call 送出的 3 個 `param` 的值。DEF-NEXT-START-POS Redo 要用，越早越好 | `docs/triage/DEF-NEXT-START-POS.md` 8.3 節 |
| 11 | 開始播放時的載入畫面：是不是全畫面、底色、轉圈圖示的大小、位置與顏色、有沒有片名、返回鍵與文字、到播放畫面出現的時間。換下一集時有沒有同樣的畫面。只記數值，不截圖。細項 11a～11i 照 `handoff/UX-LOADING-sa.md`。2026-12-18 沒做：權限檢查擋下 qa 在網頁版播正片，等使用者決定（允許 qa、使用者自己看、先不做） | `handoff/USER-UX-LOADING.md`、REQ-UX-070（UX-LOADING） |
| 14 | 換下一集時的音軌與字幕：在第 1 集把音軌換成不是預設的語言、開 1 種字幕，讓它自動換到下一集。記錄下一集開始時選到的音軌語言、字幕語言與開關。只記語言代碼。細項 14a～14e 照 `handoff/NEXT-AUDIO-sa.md` | `handoff/USER-NEXT-AUDIO.md`、REQ-PLAY-063（PLAY-NEXT-AUDIO 的字幕部分） |
| 15 | 片頭的位置：播 1 部有片頭的影集，網頁版有沒有「跳過片頭」按鈕，出現與消失的時間。manifest 或其他回應中片頭區段的欄位名稱與型別（`docs/ux-flow/research.md` 第 7 節第 1、2 項：manifest 有沒有片頭位置、「略過介紹」對應什麼區段）。Disney+ 同樣的項目用 Disney+ 帳號另外做。只記欄位名稱、型別與時間 | `docs/ux-flow/research.md` 第 1、7 節（UX-SKIP-NF） |
| 16 | 我的清單的寫入：網頁版加入與移出我的清單時，`AddToPlaylist`、`RemoveFromPlaylist` 的 persistedQuery `id` 與版本、`entityId` 的格式、`trackId` 和哪個回應的欄位相同。會改帳號資料：只用原本不在清單的片，做完移除。不用播放 | `docs/ux-flow/research.md` 第 7 節第 8 項（UX-MYLIST-NF） |
| 29 | Netflix 開始播放時的預設音軌：(a) manifest 的音軌相關欄位（例如 `defaultTrackOrderList`、`isNative`），每條軌的語言代碼與順序，只記欄位名稱與語言代碼。(b) 網頁版第 1 次播 1 部片時選到的音軌，和設定檔語言設定的關係。(c) 把 1 部片換成不是預設的音軌，離開後從詳細頁重播：同一部片與另一部片的預設音軌各是什麼（服務端有沒有記住每部片或設定檔的選擇）。每部播 10 秒以內，每播完 1 部確認 license 已釋放 | `handoff/USER-AUDIO-DEFAULT.md`（NF-AUDIO-PREF），結果給 sa、lead |
| 30 | Disney+ 同第 29 項的 (b)、(c)。併入 DSN-OBS-AUD，用第 21 項那次的 Disney+ 租約，不用 Netflix 租約。每部播 10 秒以內，每播完 1 部確認 license 已釋放 | `handoff/USER-AUDIO-DEFAULT.md`（DSN-OBS-AUD、DSN-AUDIO-PREF），結果給 sa、lead |

## 預告片（R-UXTRAILER，2026-12-18）

- 來源：`wt/lead-build/trailer-obs-pm.md`。細節在 `docs/ux-flow/research-trailer.md` 第 7 節（PR #349）。
- 網頁版的自動預告會取得 license。第 18～20 項要用 Netflix 租約，和要播放的項目排在同一次租約內做。做完確認 license 已釋放。
- 用 nf-web Chrome（CDP 9336，無頭）。只記欄位名稱、數量、種類與 id。不記 URL 的查詢參數、token 與 license 內容。
- 第 22～26 項是 UX-TRAILER-BTN（REQ-UX-072）的觀察，可以和第 19、20 項一起做。第 24～26 項要播預告，用同一次 Netflix 租約。
- 第 18～20、22～26 項已做（`docs/qa/NF-OBS-TRAILER.md`，3ef79cd5）。要補做的項目列在報告最後一節。第 31 項是 lead 決定 119 加的，還沒做。
- 第 31、35～41 項已做（`docs/qa/NF-OBS-1219.md`，DEF-SEEK-SHRINK 的同一次租約，2026-12-19）。結果交 sa、lead。第 29 項沒有做，留到下一次租約。
- 第 29、42～44 項已做（`docs/qa/NF-OBS-1219.md` 第 2 次租約，2026-12-19）。DEF-NF-PINOT-ORDER 取消（2 邊相同）。第 29 項結果交 sa（NF-AUDIO-PREF）。
- research-trailer 的 T-5（名額已滿時開詳細視窗）不做（lead 決定）。它要同時播 2 部，違反單一租約的規則。

| # | 項目 | 研究文件 | 結果給誰 |
|---|---|---|---|
| 18 | 滑鼠停在一般排的 1 張卡片，等預告播 10 秒，再移開。記錄：預告 id 的欄位名稱、`licensedmanifest` 的次數、license 請求的次數與時間點、移開後 10 秒內有沒有 release 請求、`<video>` 的解析度、編碼與有沒有加密 | T-1 | swe 或 sa（research-trailer 的 [待觀察]），lead |
| 19 | 開 1 部電影的詳細視窗，預告播 10 秒後關閉。記錄第 18 項的內容。另記錄 `promoVideoId` 和播放的 `<video>` 來源是否對應，license 請求是預告的還是正片的 | T-2 | 同上 |
| 20 | 在詳細視窗的「預告片和更多」區塊點 1 個預告。記錄網址的 id、`<video>` 有沒有加密、播放時有沒有 license 請求 | T-3 | 同上 |
| 21 | Disney+：停在 1 張卡片 10 秒，再開 1 部片的詳細頁 10 秒。記錄網頁版是否自動播預告、`getPage` 回應的 `actions[].type` 清單、`mediaPayload` 的次數、播放清單 `#EXT-X-KEY` 的 `METHOD`、license 請求的次數。用 Disney+ 帳號，不用 Netflix 租約 | T-4 | 同上 |
| 22 | 預告按鈕的位置：詳細視窗中手動播預告的入口在哪裡（上方按鈕列，或「預告片和更多」區塊）。是第幾個區塊，在集數清單的上面或下面。不用播放 | `handoff/UX-TRAILER-BTN-obs-sa.md` A | sa（REQ-UX-072） |
| 23 | 預告按鈕的樣式：入口的寬高、圓角、底色、文字或圖示、字級與顏色，滑鼠停留時的變化。區塊中每個預告的縮圖大小與標題的字級。不用播放 | `handoff/UX-TRAILER-BTN-obs-sa.md` B | sa（REQ-UX-072） |
| 24 | 預告結束：預告播完時與按返回時，各回到哪個畫面（詳細視窗、首頁或其他） | `handoff/UX-TRAILER-BTN-obs-sa.md` C | sa（REQ-UX-072） |
| 25 | 觀看進度：播預告 30 秒再返回。記錄「繼續觀看」排有沒有出現這部片或改變位置，這部片的詳細視窗播放鍵文字有沒有變成「繼續播放」 | `handoff/UX-TRAILER-BTN-obs-sa.md` D | sa（REQ-UX-072） |
| 26 | 預告的播放畫面：有沒有下一集按鈕、選集清單、跳過按鈕 | `handoff/UX-TRAILER-BTN-obs-sa.md` E | sa（REQ-UX-072） |
| 31 | 預告的 manifest 請求（lead 決定 119 第 3 點）：網頁版播預告時送的、沒有 `licensed` 的 `/playapi/cadmium/manifest/1`，記錄請求本文的鍵名（是不是 MSL 包裝），與 `viewableIds` 和詳細視窗資料的 `promoVideo.id` 是否相同。只記鍵名與「相同或不同」，不記值與 id。只用網頁版本身會送的請求。和 `docs/qa/NF-OBS-TRAILER.md`「下次要補的項目」的第 19 項一起做 | lead 決定 119 | lead，sa（REQ-UX-072）。UX-TRAILER-BTN 的派工前提 |

## 規則

- 網頁版觀察中，點選集或類似內容的卡片時，只點卡片的資訊區或展開鍵，不點海報（lead，2026-12-19：NF-OBS-1219 第 40 項點海報時網頁版直接播放約 3 秒）。
- TD-NF-HOME-PINOT（PR #351）的 qa 帳號實測和第 18～27 項用同一次 Netflix 租約。
- 只記版面、欄位名稱與數值。不截服務內容的畫面，不記帳號資料。
- 觀察腳本在寫入檔案或印出前，就過濾 license 內容的值（例如 manifest 本文的 `common.challenge`、license 請求與回應的本文）。只記鍵名（lead 決定 127 第 3 點，2026-12-19）。
- 第 1～5、7～9、11～44 項的結果出來前，這些項目對應的程式不改。
