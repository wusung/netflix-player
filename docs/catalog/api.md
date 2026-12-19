# Netflix 目錄 API（依 plugin.video.netflix 整理）

本文件是 `catalog` 模組（B1～B4）的設計依據。內容只取自參考實作的原始碼。本文件沒有對 netflix.com 送過任何請求。要用真實帳號確認的事項列在第 7 節。

## 0. 來源與標記

| 項目 | 值 |
|---|---|
| Repo | https://github.com/CastagnaIT/plugin.video.netflix（MIT） |
| Commit | `7accc24cfbf2bf798c037996119e08e6334d64cb`（2025-08-24） |
| 相關文件 | `docs/player/msl.md`（同一個 commit，MSL 協定） |

本文件只描述協定行為：端點、參數、欄位、流程。本文件沒有複製參考實作的程式碼。

引用格式是 `檔名:行號`。路徑字首省略如下：

| 簡寫 | 完整路徑 |
|---|---|
| `session/` | `resources/lib/services/nfsession/session/` |
| `dirbuilder/` | `resources/lib/services/nfsession/directorybuilder/` |
| `nfsession/` | `resources/lib/services/nfsession/` |
| `msl/` | `resources/lib/services/nfsession/msl/` |
| `playback/` | `resources/lib/services/playback/` |
| `utils/` | `resources/lib/utils/` |
| `kodi/` | `resources/lib/kodi/` |
| `common/` | `resources/lib/common/` |

標記：

- **[不確定]**：原始碼沒有直接證明，是推論。第 7 節有對應的實測項目。
- **[附加元件特有]**：只為了配合 Kodi 介面。本專案不一定要做。

專有名詞：

| 詞 | 意思 |
|---|---|
| shakti | Netflix 網站的會員 API。目錄資料走 shakti 的 `pathEvaluator` 端點 |
| Falcor | Netflix 的 JSON Graph 查詢格式。請求送「路徑」，回應是一個圖 |
| 路徑（path） | 一個 JSON 陣列，例如 `["videos",11111111,"title"]` |
| jsonGraph | shakti 回應中的圖資料 |
| LoCo | List of Components。首頁的排清單。舊名是 LoLoMo（List of Lists of Movies） |
| list id | 一排的 id，是字串。每次產生首頁時可能不同 |
| video id | 片名、季、集的數值 id |

---

## 1. 總覽

### 1.1 資料來源與分工

| 資料 | 來源 | 傳輸 |
|---|---|---|
| 首頁各排、詳細資料、季與集、海報網址、搜尋、書籤位置 | shakti `pathEvaluator`（Falcor 路徑查詢） | HTTPS 表單 POST，cookie 認證 |
| 單一片名的季與集（替代來源） | shakti `metadata` | HTTPS GET，cookie 認證 |
| 海報圖片 | Netflix 圖片 CDN 網址（在 shakti 回應中） | HTTPS GET |
| manifest、license、release | MSL（`src/msl.rs`） | MSL 加密信封 |
| 觀看進度回報 | MSL events（第 3 節） | MSL 加密信封 |

- 目錄資料不走 MSL。目錄請求只帶 cookie 與 `authURL`（`session/endpoints.py:50-55`、`session/http_requests.py:152-200`）。
- MSL 只負責播放與進度回報（`msl/msl_utils.py:29-35`）。
- 兩者共用同一組 cookie 與同一次 `/browse` 取得的值。

### 1.2 從 `/browse` 取得的值

`src/msl.rs:89-126` 的 `Site::fetch` 已經抓 `https://www.netflix.com/browse`，並解析 `netflix.reactContext`。目錄 API 要再多取下面 3 個值（`utils/website.py:43-54`）：

| 值 | reactContext 路徑（`models/` 之下） | 用途 | 現有 `Site` 有沒有 |
|---|---|---|---|
| `authURL` | `userInfo/data/authURL` | 每個 shakti 請求都要帶 | 沒有 |
| API 網址字首 | `services/data/memberapi` | shakti 端點網址 = 字首 + `/pathEvaluator` | 沒有 |
| 目前 profile guid | `userInfo/data/userGuid` | header `x-netflix.request.client.user.guid` | 沒有 |
| `BUILD_IDENTIFIER` | `serverDefs/data/BUILD_IDENTIFIER` | MSL 查詢字串的 `uiversion` | 有 |
| `esn` | `esnAccessor/data/esn` | MSL | 有 |
| `preferredLocale.id` | `geo/data/preferredLocale` | MSL `languages` | 有 |
| `membershipStatus` | `userInfo/data/membershipStatus` | 不是 `CURRENT_MEMBER` 就停止 | 有（只檢查） |
| `isAdsPlan` | `truths/data/isAdsPlan` | 廣告方案判斷 | 沒有 |

- `memberapi` 是新路徑。舊路徑 `playerModel/data/config/ui/initParams/apiUrl` 已經停用（`utils/website.py:46-47`）。
- 同一個頁面中還有 `netflix.falcorCache`。它是首頁的初始 jsonGraph。只有 `CURRENT_MEMBER` 才有（`utils/website.py:84-85`）。B1 可以不用它。
- `authURL` 和 cookie 一樣是工作階段憑證。log 不可印出 `authURL` 的值。

### 1.3 cookie 與 header

cookie 名稱（`session/cookie.py:18`）：

| 名稱 | 必要 | 說明 |
|---|---|---|
| `NetflixId` | 是 | 登入工作階段 |
| `SecureNetflixId` | 是 | 登入工作階段 |
| `nfvdid` | 否 | 裝置識別 |

本文件不記錄任何 cookie 值。現有程式從 `~/.config/nfplay/cookies.json` 讀這 3 個值（`src/msl.rs:47-55` 的 `Cookies::load`）。

shakti 請求的 header（`session/http_requests.py:158-164`）：

| Header | 值 |
|---|---|
| `User-Agent` | 和 MSL 相同（`src/msl.rs:17` 的 `UA`） |
| `Cookie` | 上面 3 個 cookie |
| `Accept` | `*/*` |
| `Content-Type` | `application/x-www-form-urlencoded` |
| `x-netflix.nq.stack` | `prod` |
| `x-netflix.request.client.user.guid` | 目前 profile guid（1.2 節） |

`/browse`、`/login`、`/SignOut` 不帶後 2 個 header（`session/http_requests.py:159-161`）。

### 1.4 shakti `pathEvaluator` 請求格式

- 方法：`POST`
- 網址：`<memberapi>/pathEvaluator`（`session/endpoints.py:50-55`、`session/http_requests.py:209-211`）
- 查詢字串（預設參數，`session/http_requests.py:171-181`）：

| 參數 | 值 | 參考實作的註解 |
|---|---|---|
| `drmSystem` | `widevine` | 使用的 DRM |
| `falcor_server` | `0.1.0` | 回應用 JSON Graph 格式 |
| `withSize` | `false` | 每個物件加 `size` 欄位 |
| `materialize` | `false` | 不存在的路徑是否回傳空值 |
| `routeAPIRequestsThroughFTL` | `false` | 沒有說明 |
| `isVolatileBillboardsEnabled` | `true` | 沒有說明 |
| `isTop10Supported` | `true` | 沒有說明 |
| `original_path` | `/shakti/mre/pathEvaluator` | 沒有說明 |

- 本文（`session/path_requests.py:24-34`、`session/http_requests.py:195-199`）：

```
path=<路徑1 JSON>&path=<路徑2 JSON>&...&authURL=<authURL>
```

- 每個路徑用不含空白的 JSON 編碼。參考實作的註解寫明 Netflix 拒絕含空白的 JSON（`session/path_requests.py:28`）。
- 路徑元素可以是字串、整數、陣列（多個鍵）或範圍物件 `{"from":0,"to":44}`（兩端都包含）。
- 回應是 JSON，要用的部分在 `jsonGraph`（`session/path_requests.py:34`）。
- 回應的 JSON 含 `"status":"error"` 時，代表 API 錯誤，訊息在 `message`（`session/http_requests.py:214-217`）。

**get 與 call 的差別：** 上面的格式是 Falcor **get**（讀取路徑）。Falcor **call** 呼叫服務端的函式，格式不同。

| 項目 | get | call |
|---|---|---|
| 查詢參數 | 上表的 8 個（`QUERY`） | `webp=true`、`drmSystem=widevine`、`isVolatileBillboardsEnabled=true`、`isTop10Supported=true`、`hasVideoMerchInBob=true`、`hasVideoMerchInJaw=true`、`falcor_server=0.1.0`、`withSize=true`、`materialize=true`、`original_path=/shakti/mre/pathEvaluator`、`method=call`（`CALL_QUERY`） |
| 本文 | `path=<路徑>`，可以有多個，再加 `authURL=` | `callPath=<路徑>`，1 個。每個參數 1 個 `param=<JSON>`，照順序。最後加 `authURL=` |
| 用在 | 2.1～2.6、2.8 節的讀取 | 2.9 節 `postplay` |

- call 的查詢參數取自網頁版的 `postplay` 請求（`docs/qa/DEF-NEXT-START-POS.md` 第 8 節）。`withSize=true`、`materialize=true` 只用在 call。get 的查詢參數不改。
- call 的每個值也是不含空白的 JSON，再做表單編碼。參考實作的註解：數字、字串、空白的格式不對時，服務回 HTTP 401（`session/path_requests.py:116-141`）。
- header、重試、HTTP 401／404 時重新讀 `/browse` 的處理，get 與 call 相同（1.7 節）。回應一樣讀 `jsonGraph`。
- 服務對某些路徑只回 call，不回 get。例如 `["videos",<id>,"postplay"]` 用 get 時，HTTP 200，但 `jsonGraph` 是空的（`docs/triage/DEF-NEXT-START-POS.md` 7.2 節）。

**[不確定]** 參考實作把本文當原始字串送出，沒有 URL 編碼（`session/http_requests.py:195-199`）。Python `json.dumps` 預設把非 ASCII 字元寫成 `\uXXXX`，所以中文搜尋字也是 ASCII。Rust 版可以照樣用 `\uXXXX`，或對每個值做表單編碼。搜尋字含 `&`、`+`、`%` 時，不編碼會破壞表單。第 7 節 Q7 驗證。

### 1.5 jsonGraph 的讀法

回應中的值有 3 種包裝（`utils/api_paths.py:193-303`）：

| 形式 | 意思 | 處理 |
|---|---|---|
| `{"$type":"ref","value":["videos","11111111"]}` | 參照 | 從 jsonGraph 根依 `value` 路徑取值，可以連續參照 |
| `{"$type":"atom","value":<任何 JSON>}` | 原子值 | 取 `value`。沒有 `value` 時是空值 |
| `{"$type":"sentinel"}` | 空 | 當成沒有資料 |

- 清單用數字字串當鍵：`"0"`、`"1"`。依數字排序讀取。遇到第一個沒有 `value` 的 `atom` 或 `sentinel`，清單結束（`utils/api_paths.py:160-175`、`:319-331`）。
- 有些參照多包一層 `reference`：`{"reference":{"$type":"ref",...}}`。先拿掉外層（`utils/api_paths.py:261-266`）。
- 參照路徑第一段是 `characters` 時，參考實作略過（兒童 profile 的角色）（`utils/api_paths.py:172-174`）。

### 1.6 分頁

- 清單用範圍物件分頁。參考實作每次取 45 個（`from` 到 `from+44`）（`utils/api_paths.py:19`、`session/path_requests.py:53-84`）。
- 這次回應的項目數 < 45 時，代表沒有下一頁。否則下一頁的 `from` = 上一頁的 `from` + 45。
- 參考實作的註解：伺服器拒絕資料量太大的回應。一般清單上限是 48 個（`from` 0 到 47）（`utils/api_paths.py:15-20`）。
- 只取最少欄位時，參考實作一次取 200 個（`from` 0 到 199）（`utils/api_paths.py:20`、`dirbuilder/dir_path_requests.py:273-297`）。
- 有些清單固定只回約 40 個。`length` 欄位不代表總數（`dirbuilder/dir_path_requests.py:148-149`）。

### 1.7 錯誤處理與重新整理

| 狀況 | 參考實作的處理 | 位置 |
|---|---|---|
| 連線錯誤 | 最多試 3 次 | `session/http_requests.py:57-95` |
| 連線錯誤含 `Server disconnected`，3 次都失敗 | 視為 cookie 失效，要求重新登入 | `session/http_requests.py:79-87` |
| HTTP 404 | 重新抓 `/browse` 更新 `authURL` 與 API 網址，再試 1 次。原因是 Netflix 更新 build 後 API 網址改變 | `session/http_requests.py:98-107` |
| shakti 回 HTTP 401 | 同上，重新抓 `/browse` 後再試 1 次 | `session/http_requests.py:104-107` |
| 重新整理時 `membershipStatus` 是 `ANONYMOUS` | cookie 失效，要求重新登入 | `session/http_requests.py:124-136`、`utils/website.py:111-128` |
| HTTP 逾時 | 8 秒 | `session/http_requests.py:67`、`:74` |

- 重新整理成功後，參考實作會存回新的 cookie（`session/http_requests.py:118-119`）。現有 `src/msl.rs` 不更新 cookie 檔。**[不確定]** 伺服器輪替 cookie 後，舊值多久失效。

---

## 2. 各項功能

每節的範例都用虛構 id：

| 虛構 id | 意思 |
|---|---|
| `L-ROOT` | LoCo 根 id |
| `L-0001`、`L-0002` | list id |
| `11111111` | 電影 |
| `22222220` | 影集 |
| `22222221`、`22222222` | 第 1 季、第 2 季 |
| `22222301` | 第 1 季第 1 集 |

這些數字只是示意。它們可能和真實的 video id 重複。

### 2.1 首頁清單（Pinot，失敗時用 LoCo）

2026-12-18 更新（TD-NF-HOME-PINOT，issue #350，lead 決定 111 與 issue 的 lead 決定）：首頁改用網頁版的 GraphQL Pinot 頁面。Pinot 失敗時改用下面 2.1.6 節的 `loco`。實作在 `src/catalog_pinot.rs`，請求由 `src/catalog.rs` 送。來源是 qa 的觀察 `docs/qa/DEF-NF-WEB-ORDER-obs.md` O1 與 `docs/qa/R-UXDATA-obs.md` A3、A4。做法依 `docs/triage/DEF-NF-WEB-ORDER.md` 第 5.1 節。

**[不確定]** qa 只記了型別名稱與欄位名稱，沒有記快取與回應的結構。本節的結構是推測（Apollo 正規化快取的常見形式），待 qa 觀察 O6 確認。結構不符時改用 `loco`，首頁仍可以開。

#### 2.1.1 Pinot 的請求

| 步驟 | 請求 | 什麼時候送 |
|---|---|---|
| 1 | `GET /browse` | 啟動時讀的 `Site` 已有 Pinot 區塊，而且讀取後不到 10 分鐘：不送。其他情況送 1 次。啟動時的頁面 Pinot 失敗時也送 1 次（DEF-NF-PINOT-NOCACHE） |
| 2 | `POST https://web.prod.cloud.netflix.com/graphql` `FetchMoreSections` | 有影片的排少於 `rows`，而且頁面還有下一批時。1 次取足缺少的排。1 次首頁最多送 3 次。回應的 `endCursor` 和送出的相同時停止 |
| 3 | shakti `pathEvaluator`（Falcor `videos`） | 1 次。取前 `rows` 排、每排前 `per_row` 個片子與主打區的片名、海報、書籤 |

- 第 1 步：GraphQL 快取在 `/browse` 的 `netflix.reactContext.models.graphql.data`，和 `authURL` 在同一個物件。`Site::parse` 讀 `/browse` 時同時取出 Pinot 區塊，只留在記憶體。不寫檔，不印出。
- 第 3 步的路徑和搜尋相同（2.5.2 節），另外對主打區的片子加 `synopsis` 與 `boxarts._1920x1080.jpg`。

請求數（`browse` 的首頁是 `rows` 20、`per_row` 20。數字是假資料的計數，`src/catalog.rs` 測試 `pinot_home_rows_order_billboard`、`pinot_home_request_counts`）：

| 情況 | 改前（`loco`） | 改後（Pinot） |
|---|---|---|
| 啟動後第 1 次首頁，`rows` ≤ 內嵌的排數 | 1 | 1（`videos`） |
| 啟動後第 1 次首頁，`rows` 大於內嵌的排數 | 1 | 2（`FetchMoreSections`、`videos`） |
| 10 分鐘後重新取首頁 | 1 | 2～3（再加 `GET /browse`） |
| 啟動時的頁面 Pinot 失敗，第 1 次首頁 | 1 | 2～3（再加 `GET /browse`）。第 2 次讀取也失敗時是 2（`GET /browse`、`loco`） |

#### 2.1.2 內嵌快取的讀法

| 位置 | 內容 |
|---|---|
| `ROOT_QUERY."pinotBrowsePage(...)"` | 頁面。鍵名帶參數（O1：`categoryId`、`options`），用名稱開頭比對 |
| 頁面的 `id` | `FetchMoreSections` 的 `pageId` |
| 頁面的 `sections(...)` | 區塊的 connection：`edges[].cursor`、`edges[].node`、`pageInfo.hasNextPage`、`pageInfo.endCursor` |
| `{"__ref": "<鍵>"}` | 指到快取中的另一個物件 |

區塊：

| `__typename` | 處理 |
|---|---|
| `PinotCarouselSection` | 一排。`id` 是 list id，`displayString` 是排名稱，`entities(...)` 是片子 |
| `PinotSingleItemSection` | 主打區。`entity.promotedEntity` 的 `videoId`。只用第 1 個，這個區塊不列成排 |
| 其他 | 略過 |

片子：`entities.edges[].node.unifiedEntity`。`__typename` 是 `Movie`、`Show`、`Episode`、`Season`、`Supplemental` 時收 `videoId`。沒有 `videoId` 時，從 `__ref` 的鍵（例如 `Movie:{"videoId":1}`）取。遊戲等其他種類略過。

排的欄位：

| `Row` 欄位 | 來源 |
|---|---|
| `rank` | 區塊在頁面中的順序，從 0 開始（主打區與空排保留名次，不列出） |
| `id.list_id` | 區塊的 `id` |
| `name` | `displayString` |
| `length` | `entities.totalCount`。沒有時：沒有下一頁是片子數，有下一頁是片子數加 45（估計值） |
| `context` | 照下表的順序決定 |

| 順序 | 條件 | `context` |
|---|---|---|
| 1 | `loggingData.listContext` 是字串 **[不確定]** | 該值 |
| 2 | 有 `PinotContinueWatchingEntityTreatment` 的片子 | `continueWatching` |
| 3 | 有 `PinotRankedBoxshotEntityTreatment` 的片子 | `topTen` |
| 4 | 區塊的 `eventListeners` 有 `PinotAddToPlaylistEventListener`（R-UXDATA A3）**[不確定]** | `queue`（我的清單） |
| 5 | 其他 | 空字串 |

#### 2.1.3 `FetchMoreSections`

- 本文：`operationName` `FetchMoreSections`，`extensions.persistedQuery` `{"id":"23353d4c-804d-4494-8461-d534c2761004","version":102}`。來源：`docs/qa/DEF-NF-PINOT-FETCHMORE.md` 的「NF-OBS-NEXT 第 34 項：網頁版 `FetchMoreSections` 的本文」（2026-12-18，lead 決定 123）。2026-12-17 的值 `9c523c6d-5a35-4420-aa9e-369570afc52d`（O1 第 3 項）不再使用。
- `variables`：照網頁版送 41 個。不送網頁版沒有的變數（lead 決定 122）。

| 變數 | 值 |
|---|---|
| `pageId` | 頁面的 `id` |
| `sectionsAfterCursor` | 首頁：第 1 次是快取的 `pageInfo.endCursor`。沒有時，用快取最後 1 個區塊的 `cursor`。之後是上一批的 `endCursor`。整排分頁：前一個區塊的 `cursor` |
| `sectionCount` | 首頁：8。整排分頁：1 |
| `pageSize` | 40 |
| `carouselPageSize` | 首頁（含播放後重新取「繼續觀看」）：13。整排分頁：`from` 加 45 |
| 8 個開關 | `fetchHighResCards`、`loceEnabled` 是 `true`。`channelsCardV2Enabled`、`eddEnabled`、`enableTheming`、`includeEntryPointSectionBackground`、`includeSearchDestinationCards` 是 `false` |
| 29 個 `imageParamsFor*` | 網頁版的值 |

- 值的來源：`docs/qa/TD-NF-HOME-PINOT.md` 的「DEF-NF-PINOT-FETCHMORE：網頁版 `FetchMoreSections` 的常數」節（42889484）。30 次請求的值都相同。程式中的常數是 `src/catalog_pinot.rs` 的 `FETCH_MORE_VARIABLES`。
- cursor 原樣送出服務給的值。omniplay 不自己組 cursor。
- `sectionsAfterCursor` 不送 `null`。網頁版的每 1 次請求都有 cursor。快取沒有 `endCursor`，也沒有區塊的 `cursor` 時，種類是 `field endCursor`。
- header：和搜尋相同（2.5.1 節），只改 2 個：`x-netflix.context.operation-name` 是 `FetchMoreSections`，`x-netflix.request.originating.url` 是 `https://www.netflix.com/browse`。
- 回應：`data.page.sections`，結構和內嵌快取相同，但物件直接內嵌，沒有 `__ref`。

#### 2.1.4 整排分頁與失效

- 首頁的排保留片子 id、前一個區塊的 cursor 與「有下一頁」。整排分頁（`row`、`row_op`）先用保留的 id。不夠時，用前一個區塊的 cursor 再取這個區塊（`sectionCount` 1）。
- 回應的區塊 `id` 不同，或沒有區塊：`row` 回傳 `StaleRow`，並丟掉首頁快取（6.2 節規則 2）。
- 前一個區塊沒有 cursor：這一排只能用保留的 id，不再分頁。頁面的第 1 個區塊也一樣，因為 cursor 會是 `null`（lead 決定 122）。
- 取到的頁面沒有片子時，`next` 是 `None`。服務仍然說有下一頁也一樣（服務可能限制 `carouselPageSize` 的上限）。
- 播放後，「繼續觀看」排在下次取首頁時用 cursor 重新取 1 次，順序和書籤都是新的。
- `FetchMoreSections` 在整排分頁失敗：`CatalogError::Api("row: pinot <種類>")`，連線錯誤是 `CatalogError::Network`。不改用 `loco`。

#### 2.1.5 改用 `loco`

`FetchMoreSections` 因為次數上限或 cursor 沒有前進而停止時，已有的排照常回傳。

下列情況，首頁改用 2.1.6 節的 `loco`，log 印 1 行 `[catalog] pinot failed: <種類>; using loco`：

| 情況 | `<種類>` |
|---|---|
| `/browse` 沒有 `reactContext` | `no reactContext` |
| `reactContext` 沒有 `models.graphql` | `no graphql` |
| `models.graphql.data` 不存在或不是物件 | `graphql data not object` |
| 上面 3 種、`field ROOT_QUERY` 或 `field pinotBrowsePage`，而且 HTML 有 `ROOT_QUERY`，但在 omniplay 解析的 `reactContext` 範圍之外 | `cache outside reactContext` |
| 上面 3 種、`field ROOT_QUERY` 或 `field pinotBrowsePage`，HTML 沒有 `ROOT_QUERY`，而且頁面像設定檔選擇畫面 **[不確定]** | `profile gate` |
| 欄位不符 | `field <名稱>`，例如 `field pinotBrowsePage`、`field entities` |
| `/browse` 或 `FetchMoreSections` 不是 200 | `http <狀態碼>` |
| `FetchMoreSections` 回應有 `errors` | `graphql error` |
| `FetchMoreSections` 連線錯誤（重試 3 次後） | `network` |
| `FetchMoreSections` 送了 3 次，仍然 1 排都沒有 | `fetch-more limit` |
| `FetchMoreSections` 的 `endCursor` 沒有前進，而且 1 排都沒有 | `cursor stuck` |

- log 只印種類，不印回應內容、cookie、`authURL`。
- `graphql error` 時，`pinot failed` 之前先印 1 行錯誤的結構（lead 決定 122）：

```
[catalog] pinot errors: n=<數目> kinds=<種類> paths=<路徑> [vars=<變數名稱>]
```

| 欄位 | 內容 |
|---|---|
| `n` | `errors` 的筆數 |
| `kinds` | 每筆 1 個，用 `,` 分隔。內容是 `extensions` 的 `classification`、`errorType`、`code` 的值，依這個順序用 `/` 連接。3 個都沒有時是 `-` |
| `paths` | 每筆 1 個，用 `,` 分隔。內容是 `path` 的第 1 段。沒有 `path` 時是 `-`，第 1 段是數字時是 `#` |
| `vars` | `message` 開頭是 `Variable '<名稱>'` 或 `Variable '$<名稱>'` 時，印出變數名稱，用 `,` 分隔。沒有時不印這一欄 |

- 不印 `message` 的其他文字、id、cursor 與其他值。`kinds` 與 `paths` 的值不是名稱（英數字、`_`、`.`、`-`，最多 64 個字元）時，印 `?`。
- 整排分頁的 `graphql error` 也印這 1 行。
- 設定檔選擇畫面的判斷：HTML 有 `profile-gate`、`list-profiles` 或 `ProfilesGate` 其中 1 個字串（`src/catalog_pinot.rs` 的 `GATE_MARKERS`）。**[不確定]** qa 沒有記錄選擇畫面的 HTML。這 3 個字串是選擇畫面的 class 名稱與舊的網址路徑。判斷只影響 log 的種類，不影響處理。
- 網頁版的選擇畫面也有 Pinot 快取（`docs/qa/DEF-NF-PINOT-NOCACHE.md` 第 32 項）。所以 HTML 有 `ROOT_QUERY` 時，不用 `profile gate`（DEF-NF-PINOT-GATE）。
- 範圍：`src/msl.rs` 的 `react_context` 只解析第 1 段 `netflix.reactContext = ...;</script>`。登入與 ESN 只用這一段。
- 快取在另 1 段指派（lead 決定 120，`docs/qa/DEF-NF-PINOT-GATE.md`）：網頁版的 HTML 把 Pinot 快取放在 `netflix.reactContext = ...;` 之後的另 1 個 `<script>`。寫法是 `netflix.reactContext.models.graphql = JSON.parse(<字串>);`。omniplay 照下面的規則讀：
  - 解析後的 `reactContext` 沒有 `models.graphql` 時，找第 1 個開頭是 `netflix.reactContext.models.graphql = JSON.parse(` 的 `<script>`。`=` 與 `(` 前後可以有空白。
  - 參數必須是 1 個 JS 字串字面值（`"..."` 或 `'...'`），後面只能有 `)` 與 1 個可省略的 `;`。跳脫字元接受 JSON 的寫法，加上 `\'` 與 `\xNN`。實作是 `src/msl.rs` 的 `js_string_literal`。
  - 字串的內容解析成 JSON，當成 `models.graphql`，照 2.1.2 節讀。
  - 寫法不同、跳脫字元不對、JSON 解析失敗時，不讀其他 `<script>`。種類照上表（通常是 `cache outside reactContext`），改用 `loco`。不執行 JS。
  - 成功時 log 印 1 行 `[catalog] pinot cache: read from models.graphql assignment`。
  - `reactContext` 已有 `models.graphql`，HTML 也有這段指派時，用 `reactContext` 內的。log 印 1 行 `[catalog] pinot cache: read from reactContext; models.graphql assignment not read`。網頁版執行時是後者覆蓋前者，但還沒有觀察到 2 段都有的頁面。
  - 這 2 行只印來源，不印值與 id。實作是 `src/catalog_pinot.rs` 的 `from_page` 與 `CacheSource`。
- 再讀的 `/browse` 讀不到快取時（種類是 `no graphql`、`graphql data not object`、`field ROOT_QUERY`、`field pinotBrowsePage`、`cache outside reactContext` 或 `profile gate`），先印 1 行結構診斷，再印上表的 1 行：

  ```
  [catalog] pinot cache: ROOT_QUERY <位置>, pinotBrowsePage <位置>, script <名稱>
  ```

  - `<位置>`：`none`（HTML 沒有）、`inside`（第 1 個位置在解析的 `reactContext` 範圍之內）、`outside`（在範圍之外，或沒有 `reactContext`）。
  - `<名稱>`：包含第 1 個 `ROOT_QUERY` 的 `<script>` 開頭的指派名稱，例如 `netflix.reactContext`。只有 `[A-Za-z0-9_.]`，最多 60 字元，第 1 個字元是英文字母或 `_`。不在 `<script>` 中或開頭不是名稱時印 `-`。
  - 不印值、HTML 與 id。實作是 `src/catalog_pinot.rs` 的 `cache_diag`。
- 啟動時的頁面 Pinot 失敗時，第 1 次首頁不直接改用 `loco`。log 印 1 行 `[catalog] pinot start page: <種類>; reading /browse again`，再送 1 次 `GET /browse`。這次成功就用 Pinot。仍然失敗才改用 `loco`，log 再印上表的 1 行。
- `GET /browse` 連線錯誤時回傳 `CatalogError::Network`，不改用 `loco`。Falcor `videos` 失敗時照 1.7 節處理。
- 用 `loco` 取得的首頁，整排分頁照 2.1.7 節的 Falcor 路徑。

#### 2.1.6 LoCo（失敗時用）

來源：`dirbuilder/dir_path_requests.py:51-67`、`utils/data_types.py:19-66`。

請求：`POST pathEvaluator`，路徑如下：

```
["loco","componentSummary"]
["loco",{"from":0,"to":50},"componentSummary"]
["loco",{"from":0,"to":50},{"from":0,"to":3},"reference",["title","summary"]]
```

- 第 3 個路徑取每排前 4 個片名。B1 要列出整排時，改用 2.1.7 節的整排請求。
- 參考實作另外對每排第 1 個片名加上圖片路徑（`dirbuilder/dir_path_requests.py:63-64`）。

回應中要用的欄位：

| jsonGraph 位置 | 內容 |
|---|---|
| `loco` | ref → `["locos","L-ROOT"]` |
| `locos.L-ROOT.componentSummary.value.length` | 排數 |
| `locos.L-ROOT."<n>"` | 第 n 排，ref → `["lists","L-0001"]`。n 從 0 開始，就是排名 |
| `lists.L-0001.componentSummary.value.displayName` | 排名稱（顯示用） |
| `lists.L-0001.componentSummary.value.context` | 排類型，例如 `continueWatching`、`queue`、`topTen`、`trendingNow`、`billboard` |
| `lists.L-0001.componentSummary.value.length` | 排中的片名數。0 代表空排 |
| `lists.L-0001."<m>".reference` | 第 m 個片名，ref → `["videos","11111111"]` |
| `videos.11111111.title.value` | 片名 |
| `videos.11111111.summary.value.type` | `movie`、`show`、`supplemental`（`common/videoid.py:84-95`） |
| `videos.11111111.summary.value.id` | video id |

處理：

- 參考實作刪掉 `context` 是 `billboard` 的排（`utils/data_types.py:25`、`:336-344`）。billboard 是首頁頂端的大型宣傳區。
- 參考實作不顯示 `length` 是 0 的排（`dirbuilder/dir_builder_items.py:378-379`）。
- `context` 對應的常見排：`continueWatching`（繼續觀看）、`queue`（我的片單）、`topTen`、`trendingNow`、`popularTitles`、`newRelease`（`resources/lib/globals.py:70-130`）。

範例回應（節錄，虛構）：

```json
{"jsonGraph":{
  "loco":{"$type":"ref","value":["locos","L-ROOT"]},
  "locos":{"L-ROOT":{
    "componentSummary":{"$type":"atom","value":{"length":2}},
    "0":{"$type":"ref","value":["lists","L-0001"]},
    "1":{"$type":"ref","value":["lists","L-0002"]}}},
  "lists":{
    "L-0001":{"componentSummary":{"$type":"atom","value":{"context":"continueWatching","displayName":"繼續觀看","length":1}},
              "0":{"reference":{"$type":"ref","value":["videos","11111111"]}}}},
  "videos":{"11111111":{"title":{"$type":"atom","value":"範例電影"},
                        "summary":{"$type":"atom","value":{"id":11111111,"type":"movie"}}}}}}
```

#### 2.1.7 整排片名（LoCo）

來源：`dirbuilder/dir_path_requests.py:144-159`、`utils/api_paths.py:50-57`。

```
["lists","L-0001",{"from":0,"to":44},"reference",[<欄位清單>]]
["lists","L-0001","componentSummary"]
```

- 欄位清單用 2.2 節的欄位。分頁依 1.6 節。
- list id 每次產生首頁時可能改變。參考實作用 `context` 重新找特定的排，例如 `continueWatching`（`dirbuilder/dir_path_requests.py:87-92`）。原始碼沒有證明一般分類排的 `context` 在同一個首頁中不重複。所以 B1 用 list id 指定一排，不用 `context`（6.2 節）。
- B1 不可把 list id 存到下次啟動。
- **[不確定]** 舊的 list id 失效時，回應的形式。可能是沒有 `lists.<list id>`，或是 `sentinel`。B1 把這兩種都當成失效（6.2 節）。第 7 節 Q13 驗證。

### 2.2 片名詳細資料

來源：`utils/api_paths.py:50-57`、`:98-120`、`dirbuilder/dir_path_requests.py:299-305`。

請求：

```
["videos",[11111111],[<欄位清單>]]
["videos",[11111111],["genres","cast","directors","creators","tags"],{"from":0,"to":10},["id","name"]]
```

- 第 2 段可以放多個 video id，一次查多部。

參考實作請求的欄位：`requestId`、`summary`、`title`、`synopsis`、`regularSynopsis`、`evidence`、`queue`、`inRemindMeList`、`episodeCount`、`info`、`maturity`、`runtime`、`seasonCount`、`availability`、`trackIds`、`releaseYear`、`userRating`、`numSeasonsLabel`、`bookmarkPosition`、`creditsOffset`、`dpSupplementalMessage`、`watched`、`delivery`、`sequiturEvidence`、`promoVideo`、`itemSummary`（`utils/api_paths.py:51-54`）。

詳細頁要用的欄位：

| 欄位（`videos.<id>.` 之下） | 內容 | 位置 |
|---|---|---|
| `title.value` | 片名 | `utils/api_paths.py:99` |
| `synopsis.value` | 簡介。參考實作的註解寫明 `regularSynopsis` 會回英文，所以不用它 | `utils/api_paths.py:101` |
| `releaseYear.value` | 年份 | `utils/api_paths.py:100` |
| `maturity.value.rating.value` | 分級字串 | `utils/api_paths.py:111` |
| `runtime.value` | 長度，單位秒（電影） | `utils/api_paths.py:112`、`kodi/infolabels.py:318-332` |
| `seasonCount.value` | 季數（影集） | `utils/api_paths.py:103` |
| `episodeCount.value` | 總集數（影集） | `utils/api_paths.py:106` |
| `summary.value.type` | `movie` 或 `show` | `common/videoid.py:86` |
| `bookmarkPosition.value` | 書籤位置，單位秒。沒有書籤時是 -1 | `kodi/infolabels.py:341-342`、`playback/am_video_events.py:192-193` |
| `creditsOffset.value` | 片尾字幕開始位置，單位秒 | `kodi/infolabels.py:321-332` |
| `requestId.value` | 進度回報用（第 3 節） | `playback/am_video_events.py:196` |
| `trackIds.value.trackId_jaw` | 進度回報用（電影） | `playback/am_video_events.py:202` |
| `trackIds.value.trackId_jawEpisode` | 進度回報用（單集） | `playback/am_video_events.py:200` |
| `delivery.value` | 畫質資訊（`hasHDR` 等） | `kodi/infolabels.py:220-241` |
| `promoVideo` 的 `id`（atom 時是 `value.id`） | 預告 id（UX-TRAILER-BTN，REQ-UX-072）。不是正整數時，當作沒有預告。**[不確定]** 回應的形狀沒有觀察紀錄 | `utils/api_paths.py:54` |

### 2.3 季與集

#### 2.3.1 季清單

來源：`dirbuilder/dir_path_requests.py:108-123`、`utils/api_paths.py:70-73`、`utils/data_types.py:246-257`。

```
["videos",22222220,"seasonList",{"from":0,"to":44},"summary"]
["videos",22222220,"title"]
["videos",22222220,"componentSummary"]
```

| jsonGraph 位置 | 內容 |
|---|---|
| `videos.22222220.seasonList."<n>"` | ref → `["seasons","22222221"]` |
| `seasons.22222221.summary.value.id` | 季 id |
| `seasons.22222221.summary.value.shortName` | 季的短名稱，例如「第 1 季」。參考實作取其中的數字當季數（`utils/api_paths.py:104`、`:140-144`） |
| `seasons.22222221.summary.value.length` | 這一季的集數（`utils/api_paths.py:107`） |

#### 2.3.2 集清單

來源：`dirbuilder/dir_path_requests.py:125-142`、`utils/api_paths.py:75-81`、`utils/data_types.py:260-270`。

```
["seasons",22222221,"summary"]
["seasons",22222221,"componentSummary"]
["seasons",22222221,"episodes",{"from":0,"to":44},[<集欄位>]]
["videos",22222220,["title","delivery"]]
```

集欄位：`requestId`、`summary`、`synopsis`、`regularSynopsis`、`title`、`runtime`、`releaseYear`、`queue`、`info`、`maturity`、`userRating`、`bookmarkPosition`、`creditsOffset`、`watched`、`delivery`、`trackIds`、`availability`（`utils/api_paths.py:76-78`）。

| jsonGraph 位置 | 內容 |
|---|---|
| `seasons.22222221.episodes."<n>"` | ref → `["videos","22222301"]` |
| `videos.22222301.summary.value.episode` | 集數（`utils/api_paths.py:108`） |
| `videos.22222301.summary.value.season` | 季數（`utils/api_paths.py:105`） |
| `videos.22222301.title.value` | 集名 |
| `videos.22222301.runtime.value` | 長度，單位秒 |
| `videos.22222301.bookmarkPosition.value` | 書籤位置，單位秒 |

- 單集的 video id 就是 manifest 的 `viewableId`（`docs/player/msl.md` 第 11 節）。

#### 2.3.3 替代來源：`metadata` 端點

來源：`session/endpoints.py:114-118`、`nfsession/nfsession_ops.py:208-223`。

- 方法：`GET`
- 網址：`<memberapi>/metadata`
- 參數：1.4 節的預設參數，加上 `movieid=<影集 id>`、`_=<毫秒時間>`、`authURL=<authURL>`。
- 回應：`video.seasons[]`，每季有 `id`、`seq`、`episodes[]`。每集有 `id`、`seq`（`playback/am_upnext_notifier.py:155-170`、`common/misc_utils.py:24-28`）。單集另有 `runtime`、`creditsOffset`、`watchedToEndOffset`（`playback/am_playback.py:41-47`）。
- 回應是空的時候，代表這部片已經下架，或這個 profile 的語言沒有這部片（`nfsession/nfsession_ops.py:217-222`）。

一次請求就拿到整部影集。**[不確定]** 回應有沒有集名與分級。B1 先用 2.3.1 與 2.3.2 的 pathEvaluator 路徑，`metadata` 當備用。

### 2.4 海報與圖片尺寸

來源：`utils/api_paths.py:24-43`、`kodi/infolabels.py:245-263`。

在 2.1.7、2.2、2.3 節的請求中加上下面的路徑。路徑前面接 `["videos",<id>]`，或接清單項目的 `reference`：

```
["boxarts",["_665x375","_1920x1080","_342x684"],"jpg"]
["interestingMoment",["_665x375","_1920x1080"],"jpg"]
["artWorkByType","LOGO_BRANDED_HORIZONTAL","_550x124","png"]
["storyArt","_665x375","jpg"]
```

| 路徑 | 尺寸（寬 x 高） | 用途 |
|---|---|---|
| `boxarts._342x684.jpg` | 342 x 684 | 直式海報 |
| `boxarts._665x375.jpg` | 665 x 375 | 橫式小圖，適合首頁排 |
| `boxarts._1920x1080.jpg` | 1920 x 1080 | 橫式大圖 |
| `interestingMoment._665x375.jpg` | 665 x 375 | 單集截圖（集清單用） |
| `interestingMoment._1920x1080.jpg` | 1920 x 1080 | 單集截圖大圖 |
| `artWorkByType.LOGO_BRANDED_HORIZONTAL._550x124.png` | 550 x 124 | 片名標誌圖。B1～B3 不用（見下） |
| `storyArt._665x375.jpg` | 665 x 375 | 背景圖 |

- 圖片網址在 `<路徑>.value.url`（`kodi/infolabels.py:247-253`）。
- B1～B3 不請求 `artWorkByType` 路徑。Netflix 原創片的片名標誌圖可能含 Netflix 標誌，會違反 REQ-BRW-072。
- 沒有上面的圖時，參考實作改用 `itemSummary.value.boxArt.url`（`kodi/infolabels.py:254`）。
- 參考實作把圖片網址直接交給 Kodi 下載，不帶 cookie。**[不確定]** 圖片下載不要 cookie。第 7 節 Q5 驗證。
- **[不確定]** 圖片網址的有效期限。B2 的磁碟快取鍵用 video id 加尺寸，不用整個網址。
- 建議：首頁排用 `boxarts._665x375`（每張約 665 x 375 x 4 = 約 1 MiB 解碼後），詳細頁用 `boxarts._1920x1080`。

### 2.5 搜尋

2026-12-14 改寫（DEF-SEARCH，issue #81）。Netflix 已把搜尋從 Falcor 移到 GraphQL persisted query。舊的 Falcor 路徑 `search.byTerm` 回 HTTP 200，但回應中沒有搜尋資料。

來源：`CastagnaIT/plugin.video.netflix` PR #1803（2026-08～09，未合併，分支 `Breezyslasher/plugin.video.netflix` `wip`），`resources/lib/services/nfsession/directorybuilder/dir_path_requests.py` 的 `_graphql_headers`、`_search_graphql_variables`、`_search_graphql_options`、`_post_graphql`、`_req_video_list_search_graphql`。本節只依它描述協定，不複製程式碼。實作在 `src/catalog_gql.rs`。

2026-12-17 更新（DEF-NF-WEB-ORDER-SEARCH，issue #280，lead 決定 111）：本文照網頁版現在的請求送。取得日期 2026-12-17，來源是 qa 的觀察 `docs/qa/DEF-NF-WEB-ORDER-obs.md` O2、O3。原因：舊的請求讓結果順序和網頁版不同（`docs/triage/DEF-NF-WEB-ORDER.md` 第 7、8 節）。

#### 2.5.1 第 1 步：GraphQL 取片名 id

請求：`POST https://web.prod.cloud.netflix.com/graphql`，本文是 JSON。

2026-12-17 更新（DEF-NF-WEB-ORDER-SEARCH Redo，issue #280）：header 照網頁版的搜尋請求送。來源是 qa 的觀察 `docs/qa/DEF-NF-WEB-ORDER-obs.md` O4、O5，值見 `docs/triage/DEF-NF-WEB-ORDER.md` 11.1 節。

| header | 值 |
|---|---|
| `Accept` | `*/*` |
| `Accept-Language` | `en-US,en;q=0.9`（lead 決定，triage 11.2 節。不影響順序，11.5 節） |
| `Content-Type` | `application/json` |
| `Cookie`、`User-Agent` | 和 shakti 請求相同 |
| `Origin` | `https://www.netflix.com` |
| `Referer` | `https://www.netflix.com/browse` |
| `x-netflix.context.app-version` | `Site.ui_version`（`/browse` 的 `uiVersion`）。值是空字串時不送 |
| `x-netflix.context.hawkins-version` | `6.2.0` |
| `x-netflix.context.locales` | `Site.locale`（`/browse` 的 `geo.data.preferredLocale.id`，例如 `zh-TW`） |
| `x-netflix.context.operation-name` | `SearchPageQueryResults` |
| `x-netflix.context.ui-flavor` | `akira` |
| `x-netflix.request.attempt` | `1` |
| `x-netflix.request.client.context` | `{"appstate":"foreground"}` |
| `x-netflix.request.id` | 每個請求新產生，32 個小寫 16 進位字元 |
| `x-netflix.request.originating.url` | `https://www.netflix.com/search?q=<詞>`。詞照 JavaScript `encodeURIComponent` 編碼 |
| `x-netflix.request.toplevel.uuid` | 每個請求新產生，小寫 UUID v4 |

- 不送瀏覽器自己加的 header：`sec-ch-ua*`、`sec-fetch-*`、`accept-encoding`、`content-length`、`priority`。omniplay 其他的網頁請求也不送這些（lead 決定 56）。
- 不送網頁版搜尋請求沒有的 header：`x-netflix.nq.stack`、`x-netflix.request.client.user.guid`、`X-Netflix.browserVersion`、`X-Netflix.osName`、`X-Netflix.osVersion`、`X-Netflix.uiVersion`。設定檔由 `NetflixId` cookie 決定。
- log 不寫 header 的值與 cookie。
- 401 或 404 重讀 `/browse` 後再送時，header 重新產生（新的 `request.id` 與 `toplevel.uuid`）。連線錯誤的重試用同一組 header，`attempt` 仍是 `1`。

本文不帶 `authURL`。

| 本文欄位 | 值 |
|---|---|
| `operationName` | `SearchPageQueryResults` |
| `extensions.persistedQuery` | `{"id":"2904779b-8938-46ca-90c9-94a45527e40e","version":102}` |
| `variables` | O3 第 1 項的 JSON 全文（34 個變數），常數 `SEARCH_VARIABLES`。只換下面 2 個值，其他欄位不刪不改 |
| `variables.searchTerm` | 原字，不加 `\|`，不做 form encode |
| `variables.options.session.id` | UUID v4。同一個程序只產生 1 次，之後的搜尋都用同一個（網頁版的行為，O2 第 3 項） |

`variables` 的重點值：`pageSize` 48、`carouselPageSize` 18、`endCursor` 與 `carouselAfterCursor`、`carouselVersion` 是 `null`、`maxTotalSections` 24。section 種類有 `pinotCarousel`、`pinotGallery`、`pinotList`。影片的 `canHandleEntityKinds` 是 `MOVIE`、`SHOW`、`EPISODE`、`SEASON`、`SUPPLEMENTAL`、`SPORT_EVENT`。20 個 `imageParamsFor*` 照網頁版送。海報仍然由第 2 步的 Falcor 取，畫面不受影響。

回應：

| 位置 | 內容 |
|---|---|
| `data.page.sections.edges[].node.__typename` | 只讀 `PinotGallerySection`。`PinotListSection` 是建議字，略過 |
| `….entities.edges[].node.unifiedEntity.__typename` | `Movie`、`Show` 收。`Episode`、`Season`、`Supplemental` 先收，第 2 步再依 `summary.type` 篩選。其他種類（遊戲、頻道、運動賽事等）略過 |
| `….entities.edges[].node.unifiedEntity.videoId` | 片名 id（數字或字串） |
| `….entities.edges[].node.displayString` | 片名。我們不用，片名取自第 2 步 |
| `errors[]` | 有任何一筆就是錯誤。只取 `extensions.code`，沒有時取 `message`，最多 80 字元 |

- id 依回應順序排列，去掉重複，最多 48 個（`SEARCH_MAX`，網頁版的 `pageSize`）。
- 有略過的種類時，印一行 `[catalog] search: skipped GraphQL kinds: <種類>=<數量>, …`。不印片名與 id。
- 結果只有 1 頁，`next` 是 `None`。`from` 不是 0 時回傳空頁面，不送請求。
- persisted query id 是 Netflix 網頁版的常數，網頁版改版時可能失效。失效時回應是 `errors` 或非 200，`search` 回傳錯誤，不會變成空結果，也不改用舊的 id。新的 id 要從網頁版取得。

#### 2.5.2 第 2 步：Falcor 取片名與海報

id 清單不是空的時，送 1 個 shakti `pathEvaluator` 請求（1.4 節格式）：

```
["videos",["<id1>","<id2>",…],["title","summary","runtime","bookmarkPosition"]]
["videos",["<id1>","<id2>",…],"boxarts","_665x375","jpg"]
```

- 讀法和首頁排的片名相同（2.1.7 節）。結果依第 1 步的順序。
- 第 1 步是 `Episode`、`Season`、`Supplemental` 的 id，只在 `summary.type` 是 `movie` 或 `show` 時留下。理由：詳細頁只處理電影與影集。其他略過，並印一行 `[catalog] search: skipped Falcor kinds: <種類>=<數量>, …`。不印片名與 id。
- 回應中沒有 `videos.<id>` 的 id 會略過，並印一行 `[catalog] search: <n> of <m> ids without videos entry (graph keys: <頂層鍵名>)`。只印鍵名與數量。

#### 2.5.3 錯誤處理

| 情況 | 結果 |
|---|---|
| 連線錯誤 | 重試 3 次（1.7 節），之後 `CatalogError::Network` |
| HTTP 401 或 404 | 重讀 `/browse` 1 次再送。第 2 次仍失敗：`CatalogError::Api("search: GraphQL HTTP <code>")` |
| 其他非 200 | `CatalogError::Api("search: GraphQL HTTP <code>")` |
| 200，有 `errors` | `CatalogError::Api("search: GraphQL error: <code 或 message 前 80 字元>")` |
| 200，不是 JSON 或沒有 `data.page` | `CatalogError::Parse("search: GraphQL …")` |
| 200，沒有影片的種類 | 空頁面（沒有結果），不送第 2 步 |

- GraphQL 失敗時不改回 Falcor 的 `search.byTerm`。舊路徑回空資料，使用者會誤判成「沒有結果」。
- 錯誤訊息與 log 不含回應本文、cookie、`authURL`、profile guid。
- 參考實作把搜尋結果快取 900 秒。我們的快取鍵是（搜尋字，`from`），TTL 15 分鐘，錯誤不快取。

#### 2.5.4 舊的 Falcor 搜尋（2025-08，已失效）

依 commit `7accc24`（`dirbuilder/dir_path_requests.py:250-264`）：`["search","byTerm","|<搜尋字>","titles",47,{"from":0,"to":44},"reference",[<欄位清單>]]`，結果在 `search.byTerm."|<搜尋字>".titles.47` → `search.byReference."<結果 id>"`。2026 年起回應中沒有這些資料，不再使用。

### 2.6 繼續觀看（書籤位置）

來源：`resources/lib/globals.py:77-79`、`dirbuilder/dir_builder.py:174-184`、`nfsession/nfsession_ops.py:274-294`、`kodi/infolabels.py:318-345`。

- 「繼續觀看」是首頁中 `context` 等於 `continueWatching` 的排。用 2.1 節取得 list id，再用 2.1.7 節取整排。
- 也可以只查這一排的位置：

```
["loco",["continueWatching"],["context","id","index"]]
```

回應中 `locos.L-ROOT.continueWatching.value` 的第 3 個元素是排名，`locos.L-ROOT."<排名>".value[1]` 是 list id（`nfsession/nfsession_ops.py:283-291`）。

- 新的 profile 沒有這一排（`nfsession/nfsession_ops.py:288`）。
- 參考實作的註解：有些使用者的回應沒有 `locos`（`nfsession/nfsession_ops.py:286`）。
- 每個片名的進度：`bookmarkPosition.value ÷ runtime.value`。兩者單位都是秒。`bookmarkPosition` 是 -1 時代表沒有進度。
- 參考實作判定看完的方式：`creditsOffset` > 0 時，門檻 = `creditsOffset` − `runtime` ÷ 3000 × 50。否則門檻 = `runtime` × 90%（`kodi/infolabels.py:321-336`）。

**[不確定]** 影集在「繼續觀看」排中的項目是影集 id。參考實作沒有讀「目前看到哪一集」的欄位。影集項目的 `bookmarkPosition` 指哪一集，原始碼沒有證明。第 7 節 Q4 驗證。

### 2.7 其他端點（B1～B4 不用）

| 端點 | 用途 | 位置 |
|---|---|---|
| `/api/shakti/mre/playlistop` | 加入或移除我的片單 | `session/endpoints.py:133-138` |
| `/api/shakti/mre/viewingactivity` | 觀看紀錄。參考實作已停用 | `session/endpoints.py:140-145`、`utils/api_requests.py:302` |
| `/api/shakti/mre/profiles/switch` | 切換 profile。見 2.8 節 | `session/endpoints.py:80-85` |
| `pathEvaluator` 的 `callPath` 方法 | 呼叫 `refreshListByContext` 更新一排。`postplay` 也用這個方法讀（2.9 節，omniplay 有用） | `session/path_requests.py:116-141`、`nfsession/nfsession_ops.py:225-249` |

- 參考實作的註解：網站從 2023-01-15 起，停止播放後不再呼叫 `refreshListByContext`（`msl/events_handler.py:87-88`）。B4 不用它。

### 2.8 設定檔（profile）

本節回答 `docs/multiservice/plan.md` 8.2 節的問題，結果給 P1 使用。本節用 2.8 的節號，不移動第 3～7 節的節號。原因是其他文件引用這些節號。

#### 2.8.1 列出設定檔

結論：清單有 2 個來源。2 個來源的格式相同，都是 jsonGraph 的 `profilesList`。

| 來源 | 取得方式 | 參考實作的用途 | 位置 |
|---|---|---|---|
| `/browse` 頁面的 `netflix.falcorCache` | 和 1.2 節同一次 `/browse`，不多送請求 | 登入時、開啟根目錄時 | `utils/website.py:84-87`、`nfsession/nfsession_ops.py:56-60`、`:90-93`、`session/access.py:112` |
| shakti `pathEvaluator` | 1.4 節的格式，送下表的 4 個路徑 | 使用者開啟設定檔清單時。結果快取 300 秒 | `dirbuilder/dir_path_requests.py:94-106` |

`pathEvaluator` 的路徑：

| 路徑 | 取得的資料 |
|---|---|
| `["profilesList","summary"]` | 清單摘要，含 `length` |
| `["profilesList","current","summary"]` | 目前設定檔的摘要 |
| `["profilesList",{"to":5},"summary"]` | 第 0～5 個設定檔的摘要 |
| `["profilesList",{"to":5},"avatar","images","byWidth",320]` | 第 0～5 個設定檔的頭像網址，寬 320 |

讀法（`utils/api_paths.py:306-316`、`utils/website.py:132-165`）：

1. 讀 `profilesList.summary.length`，得到設定檔數 n。
2. 依序讀 `profilesList."0"` 到 `profilesList."<n-1>"`。每項可能是參照，依 1.5 節解開。
3. 讀每項的 `summary`，得到設定檔資料。
4. 解開每項的 `avatar` 參照，讀 `images.byWidth."320"`，得到頭像網址。

- 清單順序是網頁版的顯示順序。參考實作依這個順序存排序值（`utils/website.py:138-159`）。
- `falcorCache` 只在 `membershipStatus` 是 `CURRENT_MEMBER` 時存在（`utils/website.py:84`）。
- 清單是空的時候，參考實作判定錯誤（`utils/website.py:136-137`）。
- 參考實作的 `pathEvaluator` 路徑固定取第 0～5 個。P1 改用 `length` 決定範圍。

`summary` 的欄位：

| 欄位 | 意思 | 位置 |
|---|---|---|
| `guid` | 設定檔 id。切換、PIN、header 都用它 | `utils/website.py:142` |
| `profileName` | 名稱。值是 HTML 編碼，顯示前要解碼 HTML 實體，例如 `&amp;` | `utils/website.py:155-156`、`:339-345` |
| `isActive` | 是不是這個工作階段目前的設定檔 | `utils/website.py:146-147` |
| `isKids` | 是不是兒童設定檔 | `dirbuilder/dir_builder_items.py:102` |
| `isPinLocked` | 有沒有 PIN | `dirbuilder/dir_builder_items.py:97` |
| `isAccountOwner` | 是不是帳號擁有者的設定檔 | `dirbuilder/dir_builder_items.py:100`、`database/db_local.py:31-39` |
| `language` | 設定檔語言，例如 `en-US`。MSL 的 `languages` 用它（`docs/player/msl.md` 第 47 行） | `utils/website.py:150` |
| `maturityLevel` | 分級等級 | `utils/website.py:62` |

- 頭像不在 `summary` 中。頭像網址是 `avatar` → `images.byWidth."320"` 的值（`utils/website.py:60`、`:200-207`）。沒有頭像網址時，參考實作改用自己的圖示。
- 參考實作沒有列出 `summary` 的全部欄位。**[不確定]** 其他欄位與欄位型別。Q14 記下實際的欄位名稱，不記值。
- `/browse` 的 `userInfo/data/userGuid` 是目前設定檔的 guid。`userInfo/data/guid` 是帳號擁有者設定檔的 guid（`utils/website.py:28-29`）。

#### 2.8.2 切換

請求（`nfsession/nfsession_ops.py:96-132`、`session/endpoints.py:80-85`、`session/http_requests.py:152-200`）：

| 項目 | 值 |
|---|---|
| 方法與網址 | `GET https://www.netflix.com/api/shakti/mre/profiles/switch` |
| 查詢參數 | `switchProfileGuid=<guid>`、`_=<現在時間，Unix 毫秒>`、`authURL=<authURL>` |
| header | `Accept: */*`、`x-netflix.nq.stack: prod`、`x-netflix.request.client.user.guid: <切換前的設定檔 guid>`、cookie |
| 本文 | 無 |

- 網址用 `www.netflix.com`，不用 1.2 節的 `memberapi` 字首。
- header 的 guid 是切換前的值。參考實作在切換成功後才更新目前設定檔（`nfsession/nfsession_ops.py:130`）。

回應：

| 回應 | 參考實作的判定 | 位置 |
|---|---|---|
| JSON，`status` 是 `success` | 成功 | `nfsession/nfsession_ops.py:120` |
| JSON，`status` 是 `error` | 失敗。錯誤訊息在 `message` | `session/http_requests.py:111-113`、`:214-216` |
| JSON，`status` 是其他值 | 失敗。無法使用這個設定檔 | `nfsession/nfsession_ops.py:120-121` |
| HTTP 401 | 失敗。guid 已失效，例如設定檔已刪除。參考實作不重新整理工作階段 | `nfsession/nfsession_ops.py:122-124`、`session/http_requests.py:104-109` |

**[不確定]** 成功回應的其他欄位。原始碼只讀 `status`。

切換成功後，參考實作做 4 件事（`nfsession/nfsession_ops.py:125-132`）：

1. 重新抓 `/browse`，取新的 `authURL`。註解寫明目的是更新 `authURL`。
2. 把目前設定檔改成新的 guid。之後每個請求的 `x-netflix.request.client.user.guid` 都用新的 guid。
3. 把快取鍵的字首改成新的 guid（`services/cache_management.py:97-113`）。
4. 把 cookie jar 存檔。

結論：

- 切換後必須重讀 `/browse`。`authURL`、`memberapi` 字首、`userGuid` 都換成新值。
- 參考實作在切換後存 cookie 檔，但原始碼沒有寫哪個 cookie 改變。**[不確定]** 切換回應有沒有 `Set-Cookie`，改變哪個 cookie。Q15 驗證。
- 現有 `src/msl.rs` 的 `Cookies`（`src/msl.rs:74-90`）只有 3 個固定值，從檔案讀入。`Site::fetch_from`（`src/msl.rs:158-166`）不讀回應的 `Set-Cookie`。如果 Q15 證明 cookie 改變，P1 必須收下切換回應與之後 `/browse` 回應的 `Set-Cookie`，用在之後的請求。
- 目前設定檔是伺服器上的工作階段狀態，不是本機狀態。參考實作每次啟動都從 `/browse` 的 `isActive` 讀目前設定檔（`utils/website.py:146-147`、`nfsession/nfsession_ops.py:66-73`）。**[不確定]** 工作階段狀態綁在哪個 cookie 值。Q17 驗證。
- 舊的做法是 `GET /SwitchProfile?tkn=<guid>`。註解寫明 2020-05-20 起這個做法不能切換到有 PIN 的設定檔（`nfsession/nfsession_ops.py:109-113`、`session/endpoints.py:74-79`）。P1 不可用舊做法。
- 參考實作在播放中拒絕切換。註解寫明播放中切換時，MSL 與網站請求可能失敗，資料也可能送到錯誤的設定檔（`nfsession/nfsession_ops.py:103-106`）。P1 必須在播放中停用切換。
- 要切換的 guid 和目前的 guid 相同時，參考實作不送請求（`nfsession/nfsession_ops.py:99-102`）。
- 如果工作階段目前的設定檔已刪除，`/browse` 一直重新導向。參考實作清掉 cookie 再登入（`nfsession/nfsession_ops.py:69-88`）。本專案不能自動登入。**[不確定]** 這時 `/browse` 的回應形式。

#### 2.8.3 MSL

- 本專案的 MSL 用 `NETFLIXID` 認證（`docs/player/msl.md` 7.1 節）。`userauthdata` 只有 `NetflixId` 與 `SecureNetflixId` 這 2 個 cookie 值，沒有設定檔 guid（`msl/msl_request_builder.py:164-173`）。
- 參考實作的註解寫明 `NETFLIXID` 方案用網站工作階段目前的設定檔（`msl/msl_request_builder.py:165-166`）。
- 從媒體庫播放前，參考實作只切換網站的設定檔。註解寫明 MSL 自動跟著切換（`navigation/player.py:186-189`）。
- 結論：切換後不需要取得 user id token。user id token 只用在 `USER_ID_TOKEN` 與 `SWITCH_PROFILE` 方案（`msl/msl_requests.py:110-144`、`docs/player/msl.md` 7.2 節）。這 2 個方案是 Android 用的。本專案不用。
- manifest、license、進度回報（3.1 節）都用 `NETFLIXID`。所以這 3 種請求都用網站工作階段目前的設定檔。
- MSL 請求必須帶切換後的 cookie 值。**[不確定]** 如果切換後 cookie 改變，沿用舊值的請求用哪個設定檔。Q15 與 Q17 驗證。
- 一次播放的 xid 與 license 在開始播放時取得。P1 在播放中停用切換（2.8.2 節）。`stop` 事件與 license release 送出後，才可以切換。
- MSL 的 `languages`：參考實作用設定檔的 `language`（`msl/msl_request_builder.py:49`）。現有程式用 `site.locale`（3.4 節）。**[不確定]** `/browse` 的 `preferredLocale` 會不會隨設定檔改變。Q14 記下切換前後的值是否相同。

#### 2.8.4 PIN

流程（`navigation/directory_utils.py:84-116`）：

1. 讀要切換的設定檔的 `isPinLocked`。如果是 false，跳到第 5 步。
2. 顯示數字輸入框，讓使用者輸入 PIN。如果使用者取消，不切換，保留原來的設定檔。
3. 送 PIN 驗證請求。
4. 如果驗證失敗，顯示「PIN 錯誤」，不切換。
5. 送 2.8.2 節的切換請求。

請求（`utils/api_requests.py:226-239`、`session/endpoints.py:86-92`、`session/http_requests.py:152-200`）：

| 項目 | 值 |
|---|---|
| 方法與網址 | `POST https://www.netflix.com/api/shakti/mre/profileLock` |
| header | `Content-Type: application/json`、`Accept: application/json, text/javascript, */*`、`x-netflix.nq.stack: prod`、`x-netflix.request.client.user.guid: <目前設定檔 guid>`、cookie |
| 本文 | JSON 物件，4 個欄位：`pin`（使用者輸入的 PIN）、`action`（固定是 `verify`）、`guid`（要切換的設定檔）、`authURL` |

- JSON 不可含空白。參考實作的註解寫明 Netflix 拒絕含空白的 JSON（`session/http_requests.py:193`）。
- 網址用 `www.netflix.com`，不用 `memberapi` 字首。

回應（`utils/api_requests.py:237-239`、`session/http_requests.py:104-113`）：

| 回應 | 參考實作的判定 |
|---|---|
| JSON，`success` 是 `true` | PIN 正確 |
| JSON，`success` 不是 `true` | PIN 錯誤 |
| HTTP 401 | PIN 錯誤。參考實作不重新整理工作階段 |
| JSON，`status` 是 `error` | 一般錯誤，不是 PIN 錯誤 |
| 其他 HTTP 錯誤 | 一般錯誤 |

- **[不確定]** PIN 錯誤時的回應本文。**[不確定]** 連續輸入錯誤會不會鎖定。參考實作沒有處理鎖定。
- **[不確定]** 沒有先驗證 PIN 就切換到有 PIN 的設定檔時，伺服器會不會拒絕。參考實作每次都先驗證再切換。P1 照這個順序。pm 決定只用沒有 PIN 的設定檔實測，所以第 7 節不驗證這一項。
- **[不確定]** PIN 的位數。參考實作只用數字輸入框（`navigation/directory_utils.py:109`）。
- 參考實作可以把 PIN 加密存檔（`navigation/directory_utils.py:100-115`）。本專案不存 PIN（`docs/multiservice/plan.md` 8.3 節）。
- `profilehub` 端點（`session/endpoints.py:93-99`）驗證帳號密碼，用在分級限制設定，和 PIN 無關（`nfsession/nfsession_ops.py:134-159`）。P1 不用。

#### 2.8.5 其他裝置

結論：**[不確定]**。原始碼沒有直接的證據。下面是推論：

- 目前設定檔是伺服器上的工作階段狀態，用 cookie 識別（2.8.2 節）。其他裝置有自己的 cookie。推論切換不改變其他裝置的目前設定檔。Q18 驗證。
- 本專案的 cookie 從使用者的 Chrome 複製（`docs/usage.md` 第 2 節）。所以 nfview 和這個 Chrome 用同一個工作階段。推論 nfview 切換後，這個 Chrome 的目前設定檔也改變。Chrome 切換後，nfview 的目前設定檔也改變。Q17 驗證。
- 切換請求只帶 guid，不帶播放資訊。推論切換不中斷其他裝置正在播放的 session，也不釋放播放名額。驗證這一項要同時播 2 部片，違反「同一時間只播一部」的規則。所以第 7 節不驗證這一項。

#### 2.8.6 和現有程式的對應（P1）

| 需要 | 現有程式 | P1 要做 |
|---|---|---|
| 設定檔清單 | 沒有 | 解析 `/browse` 的 `falcorCache` 的 `profilesList`。這樣不多送請求。切換選單重新整理時，送 2.8.1 節的 `pathEvaluator` 路徑 |
| 目前設定檔 | `Site.profile_guid`，取自 `userGuid`（`src/msl.rs:115-116`、`:212`） | 不變。切換後重讀 `/browse` 更新 |
| shakti header | `src/catalog.rs:739` 用 `profile_guid` | 不變。用重讀後的 `Site` |
| cookie | 固定 3 個值（`src/msl.rs:74-90`） | 依 Q15 結果，收下 `Set-Cookie` |
| 啟動 | 沒有選擇 | 讀記住的 guid。如果 guid 不在清單中，顯示選單（REQ-PRF-012）。如果 guid 和 `userGuid` 不同，送切換請求 |
| log | 1.2 節規定 `authURL` 不寫 log | guid、PIN 也不寫 log（REQ-PRF-016、017）。錯誤訊息不含 guid 與 PIN |

---

### 2.9 片尾資料（postplay）

來源：qa `docs/qa/DEF-NEXT-START-POS.md` 第 2 節（數值）、第 8、9 節（call 的格式與參數），`docs/qa/R-UXDATA-obs.md` B3（欄位名稱）。用途：換集時下一集的開始位置（REQ-UX-036，DEF-NEXT-START-POS）。本節用 2.9 的節號，不移動第 3～7 節的節號。

請求是 Falcor **call**（1.4 節），不是 get：

```
POST <memberapi>/pathEvaluator?<CALL_QUERY>
本文：callPath=["videos",<播放中的集 id>,"postplay"]&param="webp"&param=false&param=false&authURL=<authURL>
```

- 3 個 `param` 依序是 `"webp"`、`false`、`false`。都是常數，沒有識別碼（`docs/qa/DEF-NEXT-START-POS.md` 第 9 節）。不送片子 id 以外的識別碼。
- 用 get（`path=`）送同一個路徑時，服務回 HTTP 200，但 `jsonGraph` 是空的（`docs/triage/DEF-NEXT-START-POS.md` 7.2、8.1 節）。
- log 不印本文、`authURL` 與 `param` 的值。
- 網頁版在播放開始後約 2.7 秒送出（R-UXDATA-obs B1）。omniplay 在播放畫面開啟後，用背景工作送 1 次（`Catalog::postplay`）。
- 回應的 `videos.<id>.postplay` 是 atom。值是清單，第 1 項是資料（`postplay.value[0]`）。值是單一物件時，照同樣的方式讀。

omniplay 只讀下面 3 個值，其他欄位不存：

| 值 | 欄位 | 用途 |
|---|---|---|
| 下一集 id | `items[0].actions[0].videoId`。沒有時用 `items[0].videoId` | 和要播的集比對 |
| 下一集的銜接位置（毫秒） | `items[0].actions[0].seamlessStartMillis` | 下一集的開始位置 |
| 本集的銜接結束位置（毫秒） | `currentEpisodeSeamlessData.seamlessEndMillis` | 只存，不用（倒數的位置，triage 6.2 節的後續任務） |

qa 的數值（影集 81697769 第 1 季，第 5 集 81697779）：

| 欄位 | `currentEpisodeSeamlessData`（第 5 集） | `items[0].actions[0]`（第 6 集 81697780） |
|---|---|---|
| `seamlessStartMillis` | 10010 | 5922 |
| `seamlessEndMillis` | 3653900 | 3698778 |
| `seamlessCountdownSeconds` | 5 | 沒有 |

- 網頁版自動換到第 6 集，第 1 次讀到的位置是 6.246 秒。這和 5922 毫秒相符（triage 6.1 節）。
- 下面的情況回傳 None，log 印 1 行 `postplay: none (<原因>)`：沒有 `postplay`、清單是空的、缺上表的下一集 id 或 `seamlessStartMillis`、請求失敗。播放不受影響，下一集從 0 秒開始。
- 單元測試的假回應：`tests/fixtures/postplay/episode.json`。

開始位置的規則（`playreport::next_start`）：

1. 下一集有 bookmark，而且沒有看完（2.6 節）：從 bookmark 開始。
2. 倒數結束、按「下一集」或 `N` 換集，而且下一集 id 等於要播的集，`seamlessStartMillis` 大於 0：從這個位置開始。毫秒無條件進位成秒（5922 毫秒是 6 秒）。
3. 其他情況從 0 秒開始。使用者在詳細頁或選集面板自己選集時，不用第 2 條。

**[不確定]** 電影的 `postplay` 結構沒有觀察（R-UXDATA-obs B3）。電影不讀 `postplay`。

### 2.10 影集目前這一集（卡片）

來源：lead 決定 112 與補充（`handoff/KICKOFF-lead.md`）。用途：展開卡片與「繼續觀看」排的影集進度與集名（REQ-UX-004、006，UX-CARD）。本節用 2.10 的節號，不移動第 3～7 節的節號。

請求（1 個請求，`Catalog::current`）：

```
["videos",[<影集 id>,…],"current",["title","summary","runtime","bookmarkPosition"]]
```

- `current` 的讀法和 2.2 節詳細資料的 `current` 相同（`Catalog::details`，UX-DETAILS）：`videos.<影集 id>.current` 是指向集節點的 ref。
- 欄位清單和首頁的片名欄位相同（`ITEM_FIELDS`）。集名是 `title`，季與集數是 `summary.season`、`summary.episode`（和 2.3.2 節集清單的 `summary` 相同的欄位名稱）。長度與 bookmark 的單位是秒，-1 代表沒有。
- 沒有 `current` 的影集不在結果中。缺欄位時該值是空的，不 panic。

送出時機（瀏覽畫面的 `Model::want_current`）：

| 時機 | id 清單 | 次數 |
|---|---|---|
| 卡片開始展開（滑鼠停留 0.4 秒） | 這部影集 1 個 | 每部影集 1 次 |
| 「繼續觀看」排的 1 頁載入完成 | 這一頁中、首頁資料沒有進度的影集 | 每頁 1 次 |

- 結果依片子 id 快取，首頁重新載入時清除。快取中已有的影集不再送出。
- 請求失敗時，這些影集記成失敗，卡片不顯示進度與集名。首頁重新載入前不再送出。
- log：`card current request service=<服務> why=<card|row> ids=<數量>`，結果是 `card current ready ... found=<數量>` 或 `card current failed ...`。不印片名。
- 電影不送這個請求：首頁資料已有 `runtime` 與 `bookmarkPosition`。
- **[不確定]** `current` 的 `summary` 有沒有 `episode`，沒有真實回應的紀錄（`docs/qa/R-UXDATA-obs.md` 沒有記錄 `current` 的回應內容）。沒有集數時，卡片只顯示季與集名。首頁的影集節點有沒有目前集的 `bookmarkPosition` 與 `runtime` 也沒有確認（第 7 節 Q4 只確認有 bookmark）。有的時候直接用，不送請求。
- Disney+ 沒有這個資料（`Source::current` 的預設值是空的），卡片不顯示影集的進度與集名。

### 2.11 我的清單頁

來源：issue #305 的 lead 決定（UX-NAV-MY）。需求是 REQ-UX-060。研究見 `docs/ux-flow/research-nav.md` 第 139～145 行。

- `Source::pages` 回傳 `[NavPage::My]`（`catalog::PAGES`），不送請求。其他頁回傳 `PageError::Unsupported`。
- `Source::page(NavPage::My)` 呼叫 `Catalog::my_list`。結果是 1 排：首頁中 `context` 等於 `queue` 的排（2.1 節）。片的順序和首頁相同。`generation` 與 `RowId` 和首頁的排相同，所以翻頁和首頁的排一樣用 `row_op`。`billboard` 是空的。
- 不新增請求的種類。不用 `["mylist","az",…]`，網頁用戶端沒有送過（研究第 0 節）。
- 快取中有 10 分鐘內的首頁：不送請求。
- 快取中沒有首頁或首頁已過期：送 1 次首頁請求（`Catalog::home`）。
- `queue` 排在首頁有片的排之後（沒有片）：照 `home` 補片的方式送 1 次 `home rows` 請求。之後不再送。
- 首頁沒有 `queue` 排：回傳沒有排的頁，不是錯誤。空的清單（`length` 是 0）不列在首頁中，結果相同。畫面顯示「片單中沒有內容」。
- 只讀。不加入、不移除我的清單的片。
- **[不確定]** 網頁版的我的清單頁有 6 排（UX-OBS-2 第 8 項）。其他 5 排的內容沒有確認，本版不做。
- 假資料：`tests/fixtures/browse/page-my.json` 由 `gen-pages.py` 產生，內容是 `home.json` 的 `queue` 排。

### 2.12 預告的 manifest

來源：lead 決定 125、127，觀察紀錄 `docs/qa/NF-OBS-1219.md` 第 31 項與「預告 manifest 的值」。需求是 REQ-UX-072。程式在 `src/trailer.rs`、`Msl::trailer_manifest`（`src/msl.rs`）。

- 端點：`POST https://www.netflix.com/playapi/cadmium/manifest/1`。網址沒有 `licensed`。本文是一般的 JSON，不是 MSL 信封。cookie 和網站請求相同。
- 預告 id 來自詳細頁的 `promoVideo`（2.2 節）。開詳細頁不多送請求。

查詢字串（10 個鍵中送 9 個，照網頁版的順序）：

| 鍵 | 值 |
|---|---|
| `reqAttempt` | `1` |
| `reqName` | `prefetch%2FlicensedManifest`（現有程式碼的值） |
| `reqId` | 不送：現有程式碼與觀察紀錄都沒有值 |
| `mainContentViewableId` | 詳細頁的片子 id |
| `clienttype` | `akira` |
| `uiversion` | 網站的 build identifier |
| `browsername` | `chrome` |
| `browserversion`、`osname`、`osversion` | 網站的值（和 manifest 相同） |

本文的上層鍵：

| 鍵 | 值 |
|---|---|
| `version` | `2` |
| `url` | `"manifest"` |
| `id` | 請求 id（和現有 manifest 相同的時間值） |
| `languages` | `[<網站的 locale>]` |
| `params` | 見下方 |
| `common` | `{"drmType": "widevine", "challenge": <CDM challenge 的 base64>}` |

`params`：

- 鍵只用觀察到的 38 個。值用現有 manifest 程式碼（`Msl::base_params`）的值。現有程式碼沒有的鍵，用觀察紀錄的值。
- 改用固定值的鍵：`manifestVersion` 是 `"v4"`，`isUIAutoPlay` 是 `false`（使用者按下才播），`uiContext` 是觀察紀錄的值，`viewableId` 是預告 id。
- 不送的鍵（現有程式碼與觀察紀錄都沒有值）：`liveAdsCapability`、`maxSupportedLanguages`、`scheduleEntryDirectivesCapability`、`supportsNetflixMediaEvents`。
- 沒有複數的 `viewableIds`。

challenge：

- 為了這個請求開 1 個 CDM，取 challenge 後就關閉。不送 license 請求。
- challenge 不寫進 log。

回應：

- 上層鍵是 `id`、`version`、`serverTime`、`result`、`common`、`from`。程式只讀 `result`。
- 有 `error` 或沒有 `result` 時，判定失敗。錯誤訊息只寫上層鍵名，不寫值。
- **[不確定]** `result` 的 v4 欄位名稱沒有觀察紀錄。`nfsource::from_manifest` 讀的是 `video_tracks` 等 snake_case 欄位。v4 用 camelCase（例如 `videoTracks`）時，解析會失敗。qa 實測時請確認。

加密判斷：

- manifest 的加密訊號（任 1 個）：
  - 上層的 `hasDrmStreams` 是 `true`。
  - 影片或音訊軌的 `hasDrmStreams` 不是 `false`（沒有這個欄位也算訊號）。
  - 軌道有 `drmHeader`。
  - 串流的 `isDrm` 是 `true`，或有 `drmHeaderId`。
  - manifest 沒有影片軌與音訊軌（沒有資料能證明不加密）。
- 軌道的欄位名稱 snake_case 與 camelCase 都讀。`links.license` 不算訊號。
- 沒有訊號時，引擎再檢查 init segment 的 `tenc`、`pssh`、`encv`、`enca`。都沒有時，影片用 libav 解碼，不取 license。
- 有任何 1 個訊號時，走 CDM 路徑，用一般的 license 請求，結束時送 release。

## 3. 觀看進度回報（B4）

### 3.1 端點與請求

來源：`msl/msl_utils.py:29-47`、`:223-238`、`msl/events_handler.py:67-84`、`msl/msl_request_builder.py:42-53`。

| 項目 | 值 |
|---|---|
| 端點 | `https://www.netflix.com/msl/playapi/cadmium/event/1` |
| `reqName` | `events/<事件>` |
| request data `url` | manifest 的 `links.events.href` |
| 使用者認證 | `NETFLIXID`（和 manifest 相同）（`msl/msl_requests.py:177-178`） |
| 其他 | 信封、簽章、查詢字串都和 manifest 請求相同 |

事件：

| 事件 | 意思（`msl/msl_utils.py:43-47`） |
|---|---|
| `start` | 開始播放 |
| `keepAlive` | 更新進度 |
| `engage` | 使用者操作後（暫停、跳轉、停止前）。params 多一個 `action: "User_Interaction"`（`msl/events_handler.py:196-197`） |
| `stop` | 停止播放 |
| `bind` | 用途不明。參考實作不送 |

### 3.2 時機

來源：`playback/am_video_events.py:80-147`。「tick」約 1 秒 1 次。

| 時機 | 送出的事件 | 備註 |
|---|---|---|
| 播放後第 1 個 tick | `start` | 從頭播且開始 5 秒內，`position` 送 1（不乘 1000）（`:96-98`） |
| 播放中每 60 秒 | `keepAlive` | `:103-107` |
| 暫停 | `engage` | `:113-121` |
| 恢復播放 | 不送 | `:123-125` |
| 跳轉 | `engage` | `:127-136` |
| 停止或播放結束 | `engage`，接著 `stop` | `:138-147` |
| 暫停超過 30 分鐘 | `engage`，接著 `stop`。之後停送事件，直到恢復播放。恢復後重送 `start` | `:85-90` |
| 廣告串流中 | 不送 | `:81-82` |

- 參考實作用佇列與背景執行緒送事件，佇列上限 10 筆（`msl/events_handler.py:42`）。
- 請求失敗時只寫 log，不重試，不中斷播放（`msl/events_handler.py:99-104`）。
- 參考實作的註解：伺服器不檢查格式錯誤的內容，也不回錯誤（`msl/events_handler.py:85`）。所以「沒有錯誤」不代表回報有效。

### 3.3 params 欄位

來源：`msl/events_handler.py:130-200`、`msl/msl_utils.py:85-162`。

| 欄位 | 值 | 來源 |
|---|---|---|
| `event` | 事件名稱 | |
| `xid` | 這次播放的 xid。manifest、license、release、event 用同一個 | `msl/msl_handler.py:183-184` |
| `position` | 目前位置，毫秒 | |
| `clientTime` | 現在時間，Unix 毫秒 | |
| `sessionStartTime` | 第 1 個事件的 `clientTime`。之後不變 | |
| `videoTrackId` | manifest `video_tracks[].new_track_id` | `msl/msl_utils.py:135-149` |
| `audioTrackId` | manifest `audio_tracks[].new_track_id` | `msl/msl_utils.py:116-132` |
| `timedTextTrackId` | manifest `timedtexttracks[]` 中 `isNoneTrack` 為 true 的 `new_track_id` | `msl/msl_utils.py:152-162` |
| `trackId` | 2.2 節的 `trackId_jaw`（電影）或 `trackId_jawEpisode`（單集），轉成字串 | `playback/am_video_events.py:199-202` |
| `sessionId` | `秒數 × 10000 + 1～10001 的亂數`，轉成字串。同一個播放程序固定 | `msl/events_handler.py:40` |
| `appId` | 和 `sessionId` 相同 | `msl/events_handler.py:174` |
| `playTimes` | 見下 | `msl/msl_utils.py:93-113` |
| `sessionParams` | 見下。第 1 個事件產生後不變 | `msl/events_handler.py:176-193` |

`playTimes`：

```json
{"total": <毫秒>,
 "audio": [{"downloadableId": "<音訊串流 downloadable_id>", "duration": <毫秒>}],
 "video": [{"downloadableId": "<影片串流 downloadable_id>", "duration": <毫秒>}],
 "text": []}
```

- 第 1 次的 `duration` = `position` − 1（`msl/msl_utils.py:100`）。之後 `total` 與每個 `duration` = 目前位置 × 1000（`msl/msl_utils.py:85-90`）。
- 換串流（解析度或音軌改變）時，重新計算 track id 與 `downloadableId`（`msl/msl_utils.py:74-82`）。

`sessionParams`：

| 欄位 | 值 |
|---|---|
| `isUIAutoPlay` | `false`（和 manifest 請求相同） |
| `supportsPreReleasePin` | `true` |
| `supportsWatermark` | `true` |
| `preferUnletterboxed` | `false` |
| `uiplaycontext.lolomo_id` | `"unknown"` |
| `uiplaycontext.location` | `browseTitles`（在我的片單中時是 `MyListAsGallery`） |
| `uiplaycontext.rank` | 0 |
| `uiplaycontext.row` | 0 |
| `uiplaycontext.request_id` | 2.2 節的 `requestId` |
| `uiplaycontext.track_id` | 同 `trackId`（數值） |
| `uiplaycontext.video_id` | 播放的 video id |
| `uiVersion` | `/browse` 的 `uiVersion` |

### 3.4 和現有 `src/msl.rs`、`src/netflix.rs` 的對應

B4 的交接單 Scope 必須包含 `src/msl.rs` 與 `src/netflix.rs`。

| 需要 | 現有程式 | B4 要做 |
|---|---|---|
| MSL 信封、簽章、`NETFLIXID` 認證 | `Msl::request`（私有，`src/msl.rs:269-325`） | 加公開方法 `Msl::event(&self, kind, href, params)`，內部呼叫 `request(EP_EVENTS, "events/<kind>", href, params, "")` |
| 端點常數 | 只有 `EP_MANIFEST`、`EP_LICENSE`（`src/msl.rs:18-19`） | 加 `EP_EVENTS` |
| 查詢字串 | `Msl::query`（`src/msl.rs:256-266`），已含 `reqAttempt`、`clienttype=akira`、`uiversion` | 不變 |
| request data `languages` | 用 `site.locale`（`src/msl.rs:275`） | 不變。參考實作用 profile 語言（`msl/msl_request_builder.py:49`）。**[不確定]** 兩者不同時有沒有影響 |
| xid | `negotiate`（`src/netflix.rs:131-165`）產生。只存在 `Release.xid`（`src/netflix.rs:124-128`），而 `Release` 是 `Option`（`src/netflix.rs:141`）。沒有 release href 時，xid 不會保存 | `negotiate` 另外回傳 xid，不依賴 `Release`。播放期間保留，事件也用它 |
| `links.events.href` | `negotiate` 沒有讀 | 從 manifest 讀出，和 xid 一起保存 |
| track id 與 `downloadable_id` | `pick_streams`（`src/netflix.rs:74-121`）已選出串流，但 `Prepared`（`src/netflix.rs:65-71`）沒有保存 id | `Prepared` 加上影片、音訊的 `downloadable_id` 與 `new_track_id`，以及無字幕軌的 `new_track_id` |
| `trackId`、`requestId`、書籤 | 沒有 | 播放前用 2.2 節的請求取得。參考實作用的路徑是 `["videos",[<id>],["requestId","title","runtime","queue","bookmarkPosition","watched","trackIds"]]`（`utils/api_paths.py:88-90`、`playback/am_video_events.py:205-209`） |
| 播放位置、暫停、跳轉、停止 | `engine` 模組 | `engine` 發出事件通知，B4 的回報執行緒收到後送 MSL 請求 |
| release license | 播放結束時送（`src/netflix.rs:186-191`） | **[不確定]** 先送 `stop` 再 release。參考實作兩者在不同執行緒，沒有保證順序 |
| 錯誤訊息不含敏感資料 | `src/msl.rs:52-53` 的錯誤訊息含 `NetflixId`、`SecureNetflixId` 名稱。`src/msl.rs:161` 附 HTTP 回應前 300 字。`src/msl.rs:318`、`:320`、`:322` 附 Netflix 回應內容 | 改成只含 HTTP 狀態碼與錯誤代碼。cookie 缺少時，訊息改成「cookie 檔缺少必要欄位」，不寫 cookie 名稱（REQ-BRW-070） |

- 回報必須在背景執行緒送出。MSL 請求逾時不可擋住畫面或音訊。
- 回報的 log 設計（REQ-BRW-051）：每次使用者操作寫 1 筆 log。暫停寫 1 筆（`engage`），跳轉寫 1 筆（`engage`），結束寫 1 筆。「結束」那筆含 `engage` 與 `stop` 2 個請求的結果。log 只寫操作名稱、事件名稱、位置與成功或失敗。
- 從書籤位置開始播放（REQ-BRW-023）：播放器跳轉到 `bookmarkPosition` 秒。manifest 請求不帶開始位置（`src/msl.rs:327-379` 的 `manifest` 沒有位置參數）。這時 `start` 事件的 `position` 送實際開始位置的毫秒數，不送 1。
- 現有播放器還不能跳轉：`src/player.rs:392` 的 `seek_fn` 是 `None`，`src/ui.rs:599`、`:629` 註明跳轉在 G6 才做。跳轉由 G6-SEEK 實作。B4 必須等 G6-SEEK 合併後才能做 REQ-BRW-023。

---

## 4. 風險

### 4.1 速率限制

- 參考實作沒有明確的速率限制邏輯。註解只說伺服器拒絕資料量太大的回應（`utils/api_paths.py:15-17`）。
- 每個請求最多 48 個片名，只取需要的欄位。
- 首頁開啟時，請求數控制在 3 個以內：LoCo 結構 1 個，前幾排的片名與圖片 1～2 個。
- 搜尋依 REQ-BRW-032，在使用者停止輸入 300 ms 後才送出。
- **[不確定]** 實際的速率上限。第 7 節 Q8 觀察。

### 4.2 帳號被封鎖的風險

- 本專案用網站的私有 API。Netflix 沒有公開文件，也沒有授權第三方用戶端。
- 參考實作長期公開使用，原始碼中沒有封鎖帳號的紀錄。這不代表沒有風險。
- 要降低和網頁版的差異：
  - User-Agent、`clienttype`、`uiversion` 和 `/browse` 取得的值一致。
  - 不送參考實作也不送的事件（例如 `bind`、logblob）。
  - 不大量預先抓取。只抓畫面上的排與片名。
  - 播放與進度回報用同一個 xid。
- 進度回報內容錯誤時，伺服器不回錯誤（3.2 節）。錯誤的回報可能讓「繼續觀看」顯示錯誤的位置。

### 4.3 API 版本變動

- 參考實作中有多處依日期記錄的修正，例如 API 網址路徑改變（`utils/website.py:45-47`）、MSL 端點改變（`msl/msl_utils.py:26`）、網站不再呼叫 `refreshListByContext`（`msl/events_handler.py:88`）。
- Netflix 更新 build 時，API 網址改變。處理方式是收到 HTTP 404 時重新抓 `/browse`（1.7 節）。
- 欄位缺少時，`catalog` 必須回傳空值，不可 panic。
- **[不確定]** 網頁版目前是否仍用 `pathEvaluator` 取得首頁。參考實作還在用，但網頁版可能已改用其他 API。第 7 節 Q1 驗證。如果網頁版已不用，排名與排的順序可能和網頁版不同。

### 4.4 和官方網頁版不同的行為

| 項目 | 網頁版 | 本專案（依參考實作） |
|---|---|---|
| 首頁 billboard | 有 | 刪除（2.1 節） |
| 首頁排內片名數 | 可左右無限捲動 | 一次取 45 個，捲到尾端再取下一頁 |
| 「繼續觀看」更新 | 停止播放後立刻更新 | 依進度回報。**[不確定]** 更新延遲，第 7 節 Q3 |
| 影集的「繼續觀看」 | 直接播放目前那一集 | **[不確定]** 參考實作只開季清單（2.6 節） |
| 預告片自動播放 | 有 | 不做 |
| 進度回報欄位 | 完整的追蹤資料 | 只送 3.3 節的欄位。`lolomo_id` 送 `unknown`，`row` 與 `rank` 送 0 |
| 廣告方案 | 播放廣告 | 不支援。`isAdsPlan` 為 true 時，B1 要印出警告 |

---

## 5. 可行性表

判定依本文件第 1～4 節。「有條件可行」的條件寫在括號中。有時間門檻的條目（010、020、021、030、031）都依 Q8 實測。原始碼只有逾時值，沒有一般回應時間。

| REQ-ID | 判定 | 依據與條件 |
|---|---|---|
| REQ-BRW-001 | 可行 | 本文件第 2 節涵蓋 6 項的請求格式、回應欄位與結論。結論見 REQ-BRW-002、003、010、012、020、021、030、040 |
| REQ-BRW-002 | 有條件可行（網頁版仍用 LoCo 排序，Q1、Q2） | 2.1 節取得排名與片名。排名是 `locos.<根>."<n>"` 的 n。刪掉 billboard 後再比對 |
| REQ-BRW-003 | 可行 | 2.2 節的 `title`、`releaseYear`。2.3 節的季清單與每季 `length` |
| REQ-BRW-004 | 可行 | 參考實作對連線錯誤試 3 次（1.7 節）。「重試」按鈕是 B3 的介面工作 |
| REQ-BRW-010 | 有條件可行（網頁版排序相同，Q1、Q2。回應時間，Q8） | 首頁需要 `/browse` 1 次加 shakti 1～2 次。參考實作的逾時是 8 秒，原始碼沒有一般回應時間，要實測 |
| REQ-BRW-011 | 可行 | 純介面工作，不需要目錄 API。下一頁片名用 1.6 節分頁預先抓取 |
| REQ-BRW-012 | 有條件可行（電影可行。影集要確認 `bookmarkPosition` 指哪一集，Q4） | 2.6 節：進度 = `bookmarkPosition ÷ runtime` |
| REQ-BRW-020 | 有條件可行（回應時間，Q8） | 2.2 節的 `title`、`synopsis`、`releaseYear`、`maturity` 一次請求取得。可以先用首頁已取得的欄位顯示 |
| REQ-BRW-021 | 有條件可行（回應時間，Q8） | 2.3.1 與 2.3.2 節。集數、集名、長度都有欄位 |
| REQ-BRW-022 | 可行 | 單集 id 就是 `viewableId`（2.3.2 節）。不出現 E123 依現有 release 流程（`src/netflix.rs:167-194` 的 `play`） |
| REQ-BRW-023 | 有條件可行（G6-SEEK 合併後才能做。影集要知道目前那一集，Q4。實測見 Q11） | 2.2 節的 `bookmarkPosition`。從這個位置開始播放要用 G6-SEEK 的跳轉（3.4 節）。B4 必須等 G6-SEEK 合併 |
| REQ-BRW-030 | 有條件可行（中文搜尋字的編碼方式，Q7。回應時間，Q8） | 2.5 節。前 5 個結果和網頁版相同依實測 |
| REQ-BRW-031 | 有條件可行（回應時間，Q8） | 2.5 節：沒有 `search` 鍵或清單是空的，就是沒有結果 |
| REQ-BRW-032 | 可行 | 純介面工作（300 ms 延遲送出），不需要目錄 API |
| REQ-BRW-040 | 有條件可行（圖片下載不要 cookie，Q5） | 2.4 節的圖片網址 |
| REQ-BRW-041 | 有條件可行（快取鍵用 video id 加尺寸，Q6） | 圖片網址可能改變。用 video id 加尺寸當鍵，不受網址影響 |
| REQ-BRW-042 | 可行 | 本機快取工作，不需要目錄 API |
| REQ-BRW-043 | 可行 | 本機記憶體工作。`_665x375` 解碼後約 1 MiB，64 MiB 約可放 60 張 |
| REQ-BRW-050 | 有條件可行（進度回報讓網頁版更新，Q3） | 第 3 節的 `start`、`keepAlive`、`engage`、`stop`。參考實作用同一套流程 |
| REQ-BRW-051 | 可行 | 3.2 節：暫停送 `engage`，跳轉送 `engage`，結束送 `engage` 與 `stop`。設計：每次使用者操作寫 1 筆 log，「結束」那筆含 `engage`、`stop` 2 個請求的結果（3.4 節）。所以 3 個操作對應 3 筆 log |
| REQ-BRW-052 | 可行 | 參考實作在失敗時只寫 log，不中斷播放（3.2 節）。回報在背景執行緒送出 |
| REQ-BRW-060 | 可行 | 目錄回應只留記憶體，海報依 REQ-BRW-043 上限。B2 實測 |
| REQ-BRW-061 | 可行 | 停止操作時不送目錄請求。B3 實測 |
| REQ-BRW-062 | 可行 | 播放時目錄模組不送請求。進度回報每 60 秒 1 次，負擔可以忽略 |
| REQ-BRW-070 | 有條件可行（B4 修改 `src/msl.rs` 的錯誤訊息，B4 的 Scope 包含 `src/msl.rs`） | 現有錯誤訊息違反這條：`src/msl.rs:52-53` 含 cookie 名稱，`:161`、`:318`、`:320`、`:322` 含回應內容（3.4 節）。修改後，log 只印 video id、list id 與 HTTP 狀態碼。不印 cookie 名稱與值、`authURL`、MSL 欄位、回應本文。`catalog` 從 B1 開始依同一規則 |
| REQ-BRW-071 | 可行 | 目錄回應只快取在記憶體（6.3 節）。磁碟只存圖片 |
| REQ-BRW-072 | 可行 | 介面工作。海報是內容圖片，可以顯示。B1～B3 不請求 `artWorkByType` 片名標誌圖，因為原創片的圖可能含 Netflix 標誌（2.4 節）。其他 Netflix 圖示也不下載 |

共 27 條。

---

## 6. B1 模組建議

### 6.1 檔案

- `src/catalog.rs`：目錄 API 與 jsonGraph 解析。
- `src/msl.rs`：B1 的交接單 Scope 要包含這個檔。要改 4 處：
  1. `Site`（`src/msl.rs:67-76`）加 3 個欄位：`auth_url`、`api_url`、`profile_guid`（1.2 節）。`Site::fetch`（`src/msl.rs:89-126`）已經解析 reactContext，只要多讀 3 個路徑。
  2. `Cookies::header`（`src/msl.rs:57-63`）改成公開。`catalog.rs` 組 `Cookie` header 時要用它。
  3. `Msl::handshake`（`src/msl.rs:168`）取得 `Cookies` 與 `Site` 的所有權。兩個型別（`src/msl.rs:40`、`:67`）都沒有 `Clone`。`nfview browse` 在同一個程序中同時要 `Catalog` 與 `Msl`。建議 `Cookies` 加 `Clone`，`Site` 改成共用的 `Arc<RwLock<Site>>`，交給 `Catalog` 與 `Msl`。
  4. `Catalog` 收到 404 後重新抓 `/browse`，更新 `Site`（6.2 節）。`Msl` 必須讀到同一份 `Site`，`build_identifier`（查詢字串的 `uiversion`）才會跟著更新。用第 3 項的 `Arc<RwLock<Site>>` 處理。`Msl` 內讀 `self.site` 的地方（`src/msl.rs:256-266`、`:275`、`:282`、`:327-379`、`:382-398`）改成先取讀取鎖。`Msl::site()`（`src/msl.rs:222-224`）回傳 `&Site`，改成 `RwLock` 後不能照原樣回傳。它現在沒有呼叫端，B1 刪除它。
- 新指令 `src/bin/nfview/commands/catalog.rs`：印出首頁、詳細資料、季與集、搜尋結果（REQ-BRW-002、003）。

### 6.2 公開 API 草案

```rust
pub enum Kind { Movie, Show, Season, Episode, Supplemental, Unknown }

pub struct Image { pub url: String, pub width: u32, pub height: u32 }

pub struct TitleRef {
    pub id: u64,
    pub kind: Kind,
    pub title: String,
    pub poster: Option<Image>,      // boxarts _665x375
    pub runtime_s: Option<u32>,
    pub bookmark_s: Option<u32>,    // None 代表 -1（沒有書籤）
}

pub struct Row {
    pub rank: usize,                // LoCo 中的位置，從 0 開始
    pub list_id: String,            // 只在這次工作階段有效
    pub context: String,            // continueWatching、queue、topTen...
    pub name: String,               // displayName
    pub length: usize,
    pub items: Vec<TitleRef>,       // 第 1 頁
}

pub struct Home { pub generation: u64, pub rows: Vec<Row> }  // generation 每次重新取得首頁就加 1

pub struct Details {
    pub id: u64,
    pub kind: Kind,
    pub title: String,
    pub synopsis: String,
    pub year: Option<u16>,
    pub maturity: Option<String>,
    pub runtime_s: Option<u32>,
    pub season_count: Option<u32>,
    pub episode_count: Option<u32>,
    pub bookmark_s: Option<u32>,
    pub credits_offset_s: Option<u32>,
    pub request_id: Option<String>, // 進度回報用
    pub track_id: Option<u64>,      // trackId_jaw 或 trackId_jawEpisode
    pub backdrop: Option<Image>,    // boxarts _1920x1080
}

pub struct Season { pub id: u64, pub number: u32, pub short_name: String, pub episode_count: u32 }

pub struct Episode {
    pub id: u64,                    // manifest viewableId
    pub season: u32,
    pub number: u32,
    pub title: String,
    pub runtime_s: Option<u32>,
    pub bookmark_s: Option<u32>,
    pub still: Option<Image>,       // interestingMoment _665x375
}

pub struct Page<T> { pub items: Vec<T>, pub next: Option<u32> }  // next = 下一頁的 from

pub enum CatalogError { Network, NotLoggedIn, StaleRow, Api(String), Parse(String) }

pub struct RowId { pub generation: u64, pub list_id: String }  // 從 Home 的 Row 取得

pub struct Catalog { /* cookies、Site、HTTP agent、記憶體快取 */ }

impl Catalog {
    pub fn new(cookies: Cookies, site: Arc<RwLock<Site>>) -> Self;
    pub fn home(&self, rows: usize, per_row: usize) -> Result<Home, CatalogError>;
    pub fn row(&self, id: &RowId, from: u32) -> Result<Page<TitleRef>, CatalogError>;
    pub fn details(&self, id: u64) -> Result<Details, CatalogError>;
    pub fn seasons(&self, show_id: u64) -> Result<Vec<Season>, CatalogError>;
    pub fn episodes(&self, season_id: u64, from: u32) -> Result<Page<Episode>, CatalogError>;
    pub fn search(&self, term: &str, from: u32) -> Result<Page<TitleRef>, CatalogError>;
    pub fn continue_watching(&self) -> Result<Option<Row>, CatalogError>;
    pub fn invalidate_after_play(&self, id: u64);   // 播放結束後清掉相關快取
}

// 內部
fn path_request(&self, paths: &[serde_json::Value]) -> Result<serde_json::Value, CatalogError>; // 回傳 jsonGraph
fn resolve<'a>(graph: &'a Value, v: &'a Value) -> Option<&'a Value>;  // 處理 ref、atom、sentinel
fn list_refs<'a>(graph: &'a Value, list: &'a Value) -> Vec<&'a Value>; // 依數字鍵排序，遇到空值結束
```

設計重點：

- `row` 用首頁回傳的 `RowId`（list id 加上首頁的 `generation`）指定一排，不用 `context`。原因：原始碼沒有證明一般分類排的 `context` 不重複（2.1.7 節）。
- list id 過期時重新取得首頁，規則如下：
  1. 如果 `RowId.generation` 比 `Catalog` 目前的首頁舊，`row` 回傳 `CatalogError::StaleRow`，不送請求。
  2. 如果回應沒有 `lists.<list id>`，或它是 `sentinel`，`row` 回傳 `CatalogError::StaleRow`。同時，`Catalog` 丟掉首頁快取。
  3. 首頁快取不存在，或超過 10 分鐘（6.3 節）時，下一次 `home` 重新取得首頁，`generation` 加 1。所以規則 2 之後的 `home` 一定拿到新的 list id，不會再拿到同一個失效的 id。
  4. 呼叫端收到 `StaleRow` 時，呼叫 `home` 取得新首頁。新首頁中排的順序可能改變。呼叫端用 `context` 加上 `name` 比對，找出對應的新排。用新排取代舊排，再從同一個 `from` 取資料。
  5. 如果新首頁中找不到 `context` 與 `name` 都相同的排，焦點回到第 1 排，從 `from` 0 開始。
  6. 如果新首頁的同一排再回傳 `StaleRow`，呼叫端不再重試，顯示 REQ-BRW-004 的訊息與「重試」按鈕。這條規則防止伺服器行為和預期不同時出現迴圈。
- `continue_watching` 用 `context` 等於 `continueWatching` 找排。參考實作也這樣做（2.6 節）。
- 所有函式都是同步的 blocking 呼叫（`ureq`，和 `src/msl.rs` 相同）。GUI 在背景執行緒呼叫，用 channel 收結果。
- 收到 HTTP 404 或 401 時，內部重新抓 `/browse` 更新 `Site`，再試 1 次（1.7 節）。`Site` 放在和 `Msl` 共用的 `Arc<RwLock<Site>>` 中（6.1 節）。
- 重新抓 `/browse` 最多要 8 秒（1.7 節的逾時）。抓取時不可拿著鎖。先在鎖外抓新的 `Site`，抓到後再取寫入鎖，只做替換。這樣重新整理時，播放中的 `Msl` 事件請求仍可以取讀取鎖。
- 連線錯誤試 3 次（REQ-BRW-004）。3 次都失敗時回傳 `CatalogError::Network`。
- `CatalogError` 與 log 不可含 cookie、`authURL`、回應本文。

### 6.3 快取策略

參考實作的預設 TTL：一般清單 180 分鐘，詳細資料 30 天，我的片單 60 分鐘，搜尋 15 分鐘（`resources/settings.xml:1253-1279`、`resources/lib/services/cache_management.py:92-94`、`dirbuilder/dir_path_requests.py:250-251`）。參考實作是 Kodi 目錄，每次進入目錄就重新查詢，所以 TTL 長。本專案建議用較短的 TTL：

| 資料 | 存放 | TTL | 清除時機 |
|---|---|---|---|
| 首頁結構與各排 | 記憶體 | 10 分鐘 | 播放結束後清「繼續觀看」排 |
| 詳細資料、季、集 | 記憶體 | 60 分鐘 | 播放結束後清這部片與這一集 |
| 搜尋結果 | 記憶體 | 15 分鐘 | 無 |
| 海報圖片 | 磁碟，`$XDG_CACHE_HOME/nfview/posters/` | 依 B2 | 超過 200 MiB 時刪除最久沒用的 |
| 已解碼海報 | 記憶體 | 無 | 超過 64 MiB 時釋放最久沒顯示的 |

- 目錄回應不可寫入磁碟（REQ-BRW-071）。
- 快取鍵不含 `authURL`。
- 程序結束時，記憶體快取全部丟棄。

---

## 7. 待 qa 實測清單

只由 qa 執行。同一時間只播一部片。每次播放結束後，確認 license 已釋放。「前提」欄是該項實測前必須合併的里程碑。Q1 不需要任何里程碑，由 lead 安排 qa 實測。Q1 不擋 B0 合併。

| 編號 | 前提 | 要驗證什麼 | 用哪個請求 | 預期結果 |
|---|---|---|---|---|
| Q1 | 無 | 網頁版首頁是否仍用 `pathEvaluator` | 在 Chrome 開網頁版首頁。用 DevTools「Network」分頁，以 `pathEvaluator` 篩選 | 有 `pathEvaluator` 請求，本文含 `loco` 路徑。如果沒有，記下網頁版改用的端點路徑（不記錄 cookie 與本文的值） |
| Q2 | B1 | LoCo 排序和網頁版首頁相同 | B1 指令印出首頁（2.1 節） | 刪掉 billboard 後，前 5 排的名稱與順序和網頁版相同 |
| Q3 | B4 | 進度回報讓網頁版「繼續觀看」更新 | 播放 1 集到 10:00 後停止（3.2 節的 `start`、`keepAlive`、`engage`、`stop`） | 停止後 5 分鐘內，網頁版「繼續觀看」位置和 10:00 相差小於 30 秒。記下更新延遲 |
| Q4 | B1 | 影集在「繼續觀看」中的書籤 | B1 指令印出「繼續觀看」排。對影集項目查 2.2 節的 `bookmarkPosition`、`runtime` | 記下影集項目的 `bookmarkPosition` 指哪一集。和網頁版進度條比較 |
| Q5 | B1 | 圖片下載要不要 cookie | 從 B1 輸出取 1 個 `boxarts` 網址，用 `curl -sI <網址>`（不帶 cookie）下載 | HTTP 200，`Content-Type` 是 `image/jpeg` |
| Q6 | B1 | 圖片網址是否固定 | 隔 1 天，對同一部片再查 2.4 節的 `boxarts` 網址 | 記下網址是否相同 |
| Q7 | B1 | 中文與特殊字元搜尋 | B1 指令搜尋 3 個中文詞，再搜尋 `a&b`、`a+b`、`100%`（2.5 節） | 中文詞有結果，前 5 個和網頁版相同。`a&b`、`a+b`、`100%` 都不出現 HTTP 錯誤 |
| Q8 | B1 | 回應時間與速率 | B1 指令連續查首頁 5 次，每次間隔 10 秒。再查 5 部片的詳細資料、1 部影集 3 季的集清單、6 個搜尋字。每次印出耗時 | 首頁（`/browse` 加首頁 shakti 請求）每次總時間 < 5 秒（REQ-BRW-010）。詳細資料每次 < 2 秒（REQ-BRW-020）。季的集清單每次 < 2 秒（REQ-BRW-021）。搜尋每次 < 3 秒（REQ-BRW-030、031）。不出現 HTTP 429 或 403 |
| Q9 | B4 | 回報失敗不影響播放 | 播放中中斷網路 5 秒再恢復 | log 有回報失敗紀錄，播放繼續 |
| Q10 | B1 | `profile_guid` header 的作用 | B1 指令印出首頁，比對網頁版目前 profile 的首頁 | 兩者相同 |
| Q11 | G6-SEEK、B4 | 從書籤位置開始播放（REQ-BRW-023） | 播放 1 部電影到 10:00 後結束。從「繼續觀看」再開啟（2.6 節的 `bookmarkPosition`，3.4 節的跳轉） | 開始時間和書籤位置相差小於 30 秒。Q4 確認影集書籤指哪一集後，再用 1 集測同樣的步驟（REQ-BRW-023 的驗收用 1 集），預期結果相同 |
| Q12 | B1 | B1～B3 沒有請求片名標誌圖（REQ-BRW-072） | 不需要請求。檢查 B1～B3 的程式與 log | 沒有 `artWorkByType` 請求。顯示的圖片只有 `boxarts` 與 `interestingMoment` |
| Q13 | B1 | 舊 list id 失效時的回應形式 | B1 指令印出首頁，記下 1 個 list id。15 分鐘後重新取得首頁，再用舊 list id 查 2.1.7 節的整排請求 | 記下回應：沒有 `lists.<list id>`、`sentinel`，或仍有資料。B1 依結果確認 `StaleRow` 的判斷 |
| Q14 | P1 | 設定檔清單與欄位（2.8.1 節） | P1 指令列出設定檔。再切換到另一個沒有 PIN 的設定檔，比較切換前後 `/browse` 的 `preferredLocale` | 數量、名稱、順序和網頁版「誰在看？」相同。`isKids`、`isPinLocked` 和網頁版相符。記下 `summary` 的欄位名稱，不記值。記下 `preferredLocale` 是否改變 |
| Q15 | P1 | 切換後 cookie 與 `authURL` 是否改變（2.8.2 節） | 切換到另一個沒有 PIN 的設定檔 | 回應的 `status` 是 `success`。記下回應 `Set-Cookie` 中的 cookie 名稱。記下切換前後的 `authURL` 是否相同。只記名稱與「相同」或「不同」，不記值 |
| Q16 | P1 | 切換後目錄用新設定檔 | 從設定檔 A 切換到設定檔 B，印出首頁 | 前 3 排和網頁版 B 的首頁相同 |
| Q17 | P1 | 同一個工作階段的 Chrome 是否跟著切換（2.8.2、2.8.5 節） | nfview 從 A 切換到 B。在 cookie 來源的 Chrome 重新整理網頁版。再在 Chrome 切回 A，重新啟動 nfview | 記下 Chrome 顯示的設定檔是 A 或 B。記下 nfview 重新啟動後的 `userGuid` 是 A 或 B。只記 A 或 B，不記 guid |
| Q18 | P1 | 其他裝置的目前設定檔不變（2.8.5 節） | 在另一台裝置用另外的登入開網頁版，選 A。nfview 切換到 B。在另一台裝置重新整理網頁版 | 另一台裝置仍是 A |
| Q19 | P1 | 播放、license、進度回報用切換後的設定檔（2.8.3 節） | 從 A 切換到 B。播放 1 集 60 秒後停止 | 網頁版 B 的「繼續觀看」有這一集，A 沒有。license 已釋放 |

設定檔實測（Q14～Q19）的規則：

- 只用沒有 PIN 的設定檔（pm 決定）。不驗證 PIN 的流程。
- 不驗證「切換是否影響其他裝置正在播放的 session」。這一項要同時播 2 部片，違反「同一時間只播一部」的規則。
- 實測結束後，nfview 與 Chrome 都切回實測前的設定檔。
- 報告不記 guid、cookie、`authURL`、PIN 的值。
