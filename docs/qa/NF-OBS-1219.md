# qa 觀察紀錄：NF-OBS-NEXT 第 31、35～41 項（2026-12-19）

- **租約：** `DEF-SEEK-SHRINK`（lead 發，到 16:07）。DEF-SEEK-SHRINK 做完後，用同一次租約觀察。15:39 歸還。
- **網頁版：** lead 開的測試瀏覽器（CDP `127.0.0.1:9336`，無頭）。用 `Page.navigate` 開首頁與 `/title/<id>`。每個腳本結束時回到 `about:blank`。
- **記錄規則：** 只記欄位名稱、`__typename`、`operationName`、本文鍵名、數目與「相同或不同」。不記 cookie、token、URL 參數、cursor、帳號 id。設定檔名稱寫成 `<設定檔>`，片名不記。
- **沒有做的項目：** 第 29 項。它要用網頁版播 2～3 部並換音軌，每部之間要確認 license 已釋放。這次的時間不夠，留到下一次租約。

## 第 35 項：首頁排的順序（DEF-NF-PINOT-ORDER）

- 首頁開 2 次（15:18:47 起）。第 1 次出現設定檔選擇畫面，點 #2 1 次。

| 位置 | 快取的區塊（第 1 次） | 畫面的排（第 1 次） | 快取的區塊（第 2 次） | 畫面的排（第 2 次） |
|---|---|---|---|---|
| 1 | `PinotSingleItemSection`（看板，沒有 `displayString`） | WiFi 時代前的浪漫 | `PinotSingleItemSection` | WiFi 時代前的浪漫 |
| 2 | WiFi 時代前的浪漫 | `<設定檔>`，請繼續觀賞 | WiFi 時代前的浪漫 | `<設定檔>`，請繼續觀賞 |
| 3 | `<設定檔>`，請繼續觀賞 | 國際不凡小人物電視戲劇 | `<設定檔>`，請繼續觀賞 | 國際不凡小人物電視戲劇 |
| 4 | 國際不凡小人物電視戲劇 | 因為您觀賞過《Do Do Sol Sol La La Sol》 | 國際不凡小人物電視戲劇 | （沒有名稱） |
| 5 | 因為您觀賞過《Do Do Sol Sol La La Sol》 | （沒有名稱） | 精彩冒險任君挑選 | 因為您觀賞過《Do Do Sol Sol La La Sol》 |

- (1) 快取的路徑：`ROOT_QUERY` → `pinotBrowsePage(...)`（1 個）→ `sections(...)`，有 `edges`（8 個）、`pageInfo`、`totalCount`。
  - edge 的鍵：`__typename`、`node`。`node` 是 `__ref`。
  - `PinotSingleItemSection` 的鍵：`__typename`、`_id`、`id`、`loggingData`、`entity`、`eventListeners`。
  - `PinotCarouselSection` 的鍵：`__typename`、`_id`、`id`、`displayString`、`sectionTreatment`、`entities`、`loggingData`、`version`、`eventListeners`。
- (2) 去掉看板後，快取和畫面的前 3 排順序相同。「請繼續觀賞」在快取是第 2 個排區塊，在畫面是第 2 排。
- (3) 載入時的 GraphQL 查詢依序是：`CLCSInterstitialProfileGate`（只有第 1 次）、`CLCSInterstitialLolomo`、`DetailModal`、`MiniModalQuery` 7 次。回應都沒有含 `sections` 的路徑。
- (4) 沒有讀區塊的查詢，所以不適用。
- (5) 重開後，前 4 個區塊的順序不變，第 5 個不同。
- **判讀（triage 第 4 節的表）：** 第 3 列。快取的順序和畫面相同（「請繼續觀賞」在第 2 個），所以 omniplay 拿到的快取和網頁版不同。2026-12-18 omniplay 的第 1 排是「請繼續觀賞」（`docs/qa/DEF-NF-PINOT-FETCHMORE.md`）。

## 第 36、37 項：詳細頁的分級原因、高畫質、年份、迷你影集

- 片：81205851（影集，迷你影集）。資料在 `DetailModal` 回應的 `data.unifiedEntities[]`（`__typename` `Show`）。

| 畫面上的項目 | 欄位 | 這部片 |
|---|---|---|
| 分級（「13+」） | `contentAdvisory.certificationValue` | 有 |
| 分級原因 | `contentAdvisory.reasons[]`（鍵：`__typename`、`iconId`、`level`、`text`），另有 `contentAdvisory.i18nReasonsText`、`contentAdvisory.maturityDescription` | `reasons` 5 個，另 2 個欄位都不是空的 |
| 高畫質 | `playbackBadges[]`（字串陣列） | 3 個 |
| 年份 | `latestYear`（數字） | 有 |
| 「迷你影集」 | `numSeasonsLabel` | 有 |

- 畫面上的元素：高畫質是 `data-uia=player-feature-badge-hd`，年份是 class `year`，「迷你影集」是 class `duration`，分級是 class `maturity-number`。
- 「類似影片」的回應（`VideoDetailsModalSimilars`）的 `data.entities[]` 也有 `contentAdvisory`、`numSeasonsLabel`。
- 選集的回應（第 40 項的 `PreviewModalVideoTitleGroup`）也有 `contentAdvisory.reasons`、`playbackBadges`、`latestYear`、`numSeasonsLabel`。

## 第 38 項：鈴鐺（提醒我）

- 還沒上線的片：從「新熱門」頁的「下週上線」或「值得等待」排取 1 部。
  - 詳細頁有按鈕 `data-uia=add-to-remind-me`，`aria-label` 是「提醒我」。
  - 第 1 次按：`POST /graphql`，`operationName` `AddReminder`，本文鍵名 `operationName`、`variables`、`extensions`，`variables` 的鍵名 `enableEntityCapabilityStates`、`entityId`、`trackId`。HTTP 200。`aria-label` 變成「已設定提醒」。之後送了 8 次 `MiniModalQuery`。
  - 第 2 次按：`RemoveReminder`，本文與 `variables` 的鍵名和 `AddReminder` 相同。HTTP 200。`aria-label` 回到「提醒我」。
  - 狀態已還原（2 次按完和按之前相同）。
- 已上線的片（83162991，電影）：沒有這個按鈕。按鈕是 `play-button`、`add-to-my-list`、`thumbs-rate-button`、`audio-toggle-muted`。
- 回應欄位：`isInRemindMeList`、`isInRollingRemindersList`（在選集的回應 `PreviewModalVideoTitleGroup` 看到）。
- **沒有記錄：** 鈴鐺在按鈕列中的位置。它的父元素只有它自己，這次沒有往上找整列的順序。

## 第 39 項：集名和集數重複時的顯示

- 找到 2 部集名是「第 N 集」的影集：81205849、81167119（詳細頁的集數清單 10 列都是「第 N 集」）。
- 展開卡片（「請繼續觀賞」排的第 1 張，滑鼠停 3 秒）：卡片的文字是「第 1 季第 9 集」與進度「2 分鐘/65 分鐘」。**沒有集名的行。**
  - 這張卡片不一定是 81205849（程式沒有在卡片中找到這個 id）。所以「集名是第 N 集時」的卡片顯示，這次沒有確認 **[不確定]**。
- 詳細頁（81205849）：
  - 集數清單每列是：序號（class `titleCard-title_index`，例如「1」）、集名（class `titleCard-title_text`，例如「第 1 集」）、長度、簡介。序號與集名**照原樣重複顯示**。
  - 標題下方的目前集是「第 1 季第 1 集」，沒有集名。

## 第 40 項：「《<系列名>》選集」與「類似影片」

- 電影（83162991、70129020、20557937）：
  - 區塊順序：「《<系列名>》選集」→「類似影片」→「關於《<片名>》」。
  - 選集的卡片：83162991 有 7 張。排列是格狀（`display: grid`，3 欄），不是橫排捲動。
  - 卡片的文字種類：集數或長度（class `duration`）、年份、分級、高畫質標記、簡介。「類似影片」的卡片也是這 5 種。
  - 資料：開詳細頁時多送 1 個查詢 `PreviewModalVideoTitleGroup`，回應在 `data.entities[]`（`__typename` 有 `Show` 與 `Movie`）。`DetailModal` 的 `titleGroupMemberships[]`（鍵：`__typename`、`id`、`kind`、`siblings`、`title`），3 部的 `kind` 都是 `TITLE`，`siblings` 是 7、7、4 個。
  - 點選集的卡片（圖片中間偏上）：**直接開始播放**那 1 部（網址從 `/title/<id>` 變成 `/watch/<另 1 個 id>`，`<video>` 在播放）。沒有開詳細頁。
- 影集：81205849、81205851 的 `titleGroupMemberships` 各有 1 個（`kind` `TITLE`），但詳細頁**沒有這個區塊**。區塊是「集數」→「類似影片」→「關於」。有預告的影集另有「預告及更多資訊」，在「類似影片」之後。
- **注意：** 點選集的卡片時，網頁版播了約 3 秒，之後回到 `about:blank`。這次播放是點選造成的，不是計畫中的播放。沒有確認 license 的釋放請求。之後沒有出現 E123。

## 第 41 項：演員後面的「更多」

- 片：81205851。右欄列 3 位演員，之後接「更多」（`data-uia=tag-more`，`SPAN`）。
- 點「更多」：同一個詳細頁往下捲動 2692 px，到「關於《<片名>》」區塊（區塊頂端從 y 3399 移到 707）。網址不變，沒有開新頁，沒有展開清單。
- 請求：沒有 GraphQL 請求。只有 2 次 `/log/www/cl/2`。
- 「關於」區塊的演員是 13 位，和 `DetailModal` 的 `cast.edges` 13 個相同（`cast.pageInfo.hasNextPage` 是 false）。
- 用 `element.click()` 點時沒有捲動，用滑鼠事件（`Input.dispatchMouseEvent`）點才捲動。

## 第 31 項：預告的 manifest 請求

- 片：83162991（電影）。開詳細頁，預告自動播放約 10 秒。
- 預告的請求：`POST /playapi/cadmium/manifest/1`（沒有 `licensed`）。本文是一般的 JSON，**不是 MSL 包裝**。
  - 本文鍵名：`version`、`url`、`id`、`languages`、`params`、`common`。
  - `params` 有 38 個鍵，例如 `type`、`manifestVersion`、`viewableId`、`profiles`、`drmType`、`isUIAutoPlay`、`uiContext`。
  - `params.viewableId`（單數）和 `DetailModal` 的 `promoVideo.id`：**相同**。本文沒有 `viewableIds`（複數）。
- 同一次也送了 2 次 `/msl/playapi/cadmium/licensedmanifest/1`，本文是 MSL 包裝（不是 JSON）。

# 第 2 次租約：第 42～44、29 項與預告 manifest 的值（2026-12-19 15:44～15:50）

- **租約：** `NF-OBS-NEXT`（lead 發，到 16:29）。15:49 歸還。9336 結束時在 `about:blank`。
- **使用者的程序：** `w1A:pBV` 在選片畫面，沒有播放。

## 第 42 項：網頁版的 `GET /browse`（15:45:55）

- URL 的參數：沒有。狀態碼 200，沒有轉址。沒有出現設定檔選擇畫面。
- header 名稱（`requestWillBeSentExtraInfo`，依字母排序）：`:authority`、`:method`、`:path`、`:scheme`、`accept`、`accept-encoding`、`accept-language`、`cookie`、`priority`、`sec-ch-ua`、`sec-ch-ua-mobile`、`sec-ch-ua-model`、`sec-ch-ua-platform`、`sec-ch-ua-platform-version`、`sec-fetch-dest`、`sec-fetch-mode`、`sec-fetch-site`、`sec-fetch-user`、`upgrade-insecure-requests`、`user-agent`。

| header | 值 |
|---|---|
| `user-agent` | `Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/156.0.0.0 Safari/537.36` |
| `accept` | `text/html,application/xhtml+xml,application/xml;q=0.9,image/jxl,image/avif,image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7` |
| `accept-language` | `en-US,en;q=0.9` |
| `accept-encoding` | `gzip, deflate, br, zstd` |
| `upgrade-insecure-requests` | `1` |
| `sec-ch-ua` | `"Not:A-Brand";v="8", "Chromium";v="156", "Google Chrome";v="156"` |
| `sec-ch-ua-mobile` | `?0` |
| `sec-ch-ua-platform` | `"Linux"` |
| `sec-fetch-dest` | `document` |
| `sec-fetch-mode` | `navigate` |
| `sec-fetch-site` | `none` |
| `sec-fetch-user` | `?1` |

- cookie 名稱（依字母排序，10 個）：`NetflixId`、`OptanonConsent`、`SecureNetflixId`、`_OT_sm`、`gsid`、`netflix-sans-bold-3-loaded`、`netflix-sans-normal-3-loaded`、`nfvdid`、`pas`、`profilesNewSession`。

## 第 43 項：UA 的試驗

- 原本的 UA：`navigator.userAgent` 是 `Chrome/156.0.0.0`，和 `Browser.getVersion` 的 UA 相同。
- 用 `Network.setUserAgentOverride` 設成 omniplay 的 UA（`Chrome/108.0.0.0`），15:45:15 開首頁。之後設回原值，15:45:26 再開首頁。
- 改回的確認：`navigator.userAgent` 和原值相同，首頁請求的 `user-agent` header 也是 `Chrome/156.0.0.0`。腳本結束時關閉 CDP 連線，覆寫也隨之失效。

| 位置 | omniplay 的 UA：快取 | omniplay 的 UA：畫面 | 原本的 UA：快取 | 原本的 UA：畫面 |
|---|---|---|---|---|
| 1 | 室友同樂夜首選 | 室友同樂夜首選 | 室友同樂夜首選 | 室友同樂夜首選 |
| 2 | 因為您觀賞過《葬送的芙莉蓮》 | 因為您觀賞過《葬送的芙莉蓮》 | 因為您觀賞過《葬送的芙莉蓮》 | 因為您觀賞過《葬送的芙莉蓮》 |
| 3 | `<設定檔>`，請繼續觀賞 | `<設定檔>`，請繼續觀賞 | `<設定檔>`，請繼續觀賞 | `<設定檔>`，請繼續觀賞 |
| 4 | 外國科幻節目 | 外國科幻節目 | 韓國驚悚與懸疑推理節目 | 韓國驚悚與懸疑推理節目 |
| 5 | 亞洲運動節目 | 亞洲運動節目 | 韓國青春劇情節目 | 韓國青春劇情節目 |

- 這次快取的前 5 個都是 `PinotCarouselSection`，沒有看板的 `PinotSingleItemSection`。
- 2 種 UA 的前 3 個相同，「請繼續觀賞」都在第 3 個。快取和畫面的順序相同。

## 第 44 項：omniplay 讀首頁（15:45:35，第 43 項之後 9 秒）

- `catalog home 10 1`（執行檔 `6a3efdfe`），結束碼 0。log 有 `pinot cache: read from models.graphql assignment`，沒有 `pinot failed`。

| 排 | 名稱 | `context` |
|---|---|---|
| 1 | 室友同樂夜首選 | （空） |
| 2 | 因為您觀賞過《葬送的芙莉蓮》 | （空） |
| 3 | `<設定檔>`，請繼續觀賞 | `continueWatching` |
| 4 | 亞洲高校電視戲劇 | （空） |
| 5 | 韓國驚悚與懸疑推理節目 | （空） |

- **判讀（triage 6.3 節的表）：** 第 3 列。omniplay 的「請繼續觀賞」也在第 3 排，和網頁版（2 種 UA）相同。現在 2 邊相同，由 pm 判定是否結案。
- UA 沒有影響這次的順序。第 4、5 排 2 邊不同，網頁版 2 次之間也不同。

## 第 29 項：開始播放時的預設音軌（網頁版）

- 方式：用 `/watch/<id>` 開始播放。音軌用頁面的播放器 API 讀（`getAudioTrackList`、`getAudioTrack`），換音軌用 `setAudioTrack` 設定。每次播放 10 秒以內。
- 片：A 83162991、B 70129020（都是電影，各 14 條音軌）。
- 網頁版共播 7 次（A 5 次、B 2 次），依序如下表。

| 步驟 | 片 | 目前的音軌 | 音軌清單的第 1 條 |
|---|---|---|---|
| 1. 第 1 次播放 | A | `ja`（`isNative` true） | `ja` |
| 1. 第 1 次播放 | B | `ja`（`isNative` true） | `ja` |
| 2. 換成不是預設的音軌 | A | `zh-TW`（`isNative` false） | `ja` |
| 3. 30 秒後重播 | A | `zh-TW` | **`zh-TW`** |
| 4. 播另 1 部 | B | `zh-TW` | **`zh-TW`** |
| 5. 換回原本的音軌 | A | `ja` | `zh-TW` |
| 6. 確認 | A | `ja` | `ja` |

- (a) 音軌物件的鍵：`bcp47`、`channels`、`displayName`、`isNative`、`rawTrackType`、`subType`、`surroundFormatLabel`、`trackId`、`trackType`、`variant`。A 的清單順序：`ja`、`zh-TW`、`en`、`hi`、`es-ES`、`es`、`fr`、`ta`、`th`、`te`、`it`、`pt-BR`、`de`、`ko`。14 條的 `rawTrackType` 都是 `PRIMARY`。
- (b) 第 1 次播放選的是清單第 1 條，也就是 `isNative` true 的原文音軌（`ja`）。
  - 設定檔的語言設定沒有讀到 **[未記錄]**：`userInfo` 中沒有名稱含 lang 或 locale 的欄位。
- (c) 換音軌後，**服務端記住了選擇，而且不限於同一部片**：
  - A 重播時，清單的第 1 條變成 `zh-TW`，目前的音軌也是 `zh-TW`。
  - 另 1 部 B 也是 `zh-TW` 在第 1 條，並選它。
  - 換回 `ja` 後，A 的清單第 1 條回到 `ja`。
  - 所以服務端依設定檔記住語言，並用它重排 manifest 的音軌順序，播放器選第 1 條。**[推論]** 記的是語言還是每部片，這次只看了 2 部電影。
- **還原：** 第 6 步 A 的目前音軌是 `ja`，清單第 1 條是 `ja`，和第 1 步相同。B 在還原後沒有再播。
- **license：** 每次離開時都有 `POST /msl/playapi/cadmium/event/1`。之後也有 `pbo_licenses` 的請求，但離開時回到的首頁會自動播看板的預告，所以分不出哪一個是 release **[不確定]**。整個過程沒有 E123。
- manifest 本文（`licensedmanifest`）是 MSL 包裝，這次沒有讀它的音軌欄位。下一節的預告 manifest（一般 JSON）的回應有 `audioTracks`、`recommendedMedia.audioTrackId`、`maxRecommendedAudioRank`。

## 預告 manifest 的值（lead `qa-trailer-manifest-obs.md`）

- 片：83162991（電影）。開詳細頁，預告自動播放約 10 秒。請求：`POST /playapi/cadmium/manifest/1`，1 次。

| 項目 | 結果 |
|---|---|
| 1. 查詢字串的鍵名 | `reqAttempt`、`reqName`、`reqId`、`mainContentViewableId`、`clienttype`、`uiversion`、`browsername`、`browserversion`、`osname`、`osversion` |
| 2. 本文上層 `url` 的值 | `manifest` |
| 3. `common` | 鍵名 `drmType`（值 `widevine`）、`challenge`（值不記） |
| 5. `type` | `standard` |
| 5. `manifestVersion` | `v4` |
| 5. `drmType` | `widevine` |
| 5. `isUIAutoPlay` | `true` |
| 5. `uiContext` | `{"uiFlavor":"akira","adCanvasUICapabilities":["SlotBasedUI","CAN_SKIP_AD","CAN_SKIP_AD_BREAK"]}` |
| 5. `licenseType` | 沒有這個鍵 |
| 5. `drmVersion` | `0` |
| 5. `uiVersion` | `shakti-v6df86acd` |
| 6. 回應的上層鍵名 | `id`、`version`、`serverTime`、`result`、`common`、`from` |

- 4. `params` 有 38 個鍵。依字母排序：`clientVersion`、`contentPlaygraph`、`desiredSegmentVmaf`、`desiredVmaf`、`drmType`、`drmVersion`、`flavor`、`imageSubtitleHeight`、`isBranching`、`isNonMember`、`isUIAutoPlay`、`liveAdsCapability`、`liveMetadataFormat`、`manifestVersion`、`maxSupportedLanguages`、`osName`、`osVersion`、`platform`、`preferAssistiveAudio`、`profiles`、`requestSegmentVmaf`、`scheduleEntryDirectivesCapability`、`supportsAdBreakHydration`、`supportsNetflixMediaEvents`、`supportsPartialHydration`、`supportsPreReleasePin`、`supportsUnequalizedDownloadables`、`supportsWatermark`、`titleSpecificData`、`type`、`uiContext`、`uiPlatform`、`uiVersion`、`useBetterTextUrls`、`useHttpsStreams`、`usePsshBox`、`videoOutputInfo`、`viewableId`。
- 7. 回應中 DRM 的欄位（都是「有」）：
  - `result` 下：`drmContextId`、`drmType`、`drmVersion`、`hasDrmProfile`、`hasDrmStreams`、`links.license`。
  - 軌：`audioTracks[].streams[].isDrm`、`videoTracks[].hasDrmProfile`、`videoTracks[].hasDrmStreams`、`videoTracks[].streams[].drmHeaderId`、`videoTracks[].streams[].isDrm`。
  - 另有 `hasClearProfile`、`hasClearStreams`。
- 本文有 `common.challenge`，所以這個 manifest 請求也帶了 license 的 challenge。

## 原始資料

- qa scratchpad 的 `nfa/cdp.mjs`、`nfa/web_*.mjs`、`ob/*.json`（本機，沒有 commit）。
