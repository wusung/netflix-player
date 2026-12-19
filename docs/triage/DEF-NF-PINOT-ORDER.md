# DEF-NF-PINOT-ORDER：Pinot 首頁第 1、2 排的順序和網頁版相反

- 日期：2026-12-18
- 交接單：`wt/lead-build/triage-pinot-order.md`
- 範圍：只讀程式、fixture 與 qa 報告（main `4d7ec00f`）。沒有送 Netflix 或 Disney+ 的請求，沒有讀登入資料。

## 1. 結論

- **omniplay 沒有調整排的順序。** 從快取讀區塊到 `catalog home` 印出，順序一直是區塊在 `sections.edges` 中的順序（第 2 節）。O1 的「請繼續觀賞」在第 1 排，表示快取中它是第 1 個有片子的排區塊。
- **原因在程式外，2 種可能，程式查不出來（第 3 節）：**
  - (A) 網頁版在畫面上重排：快取的順序和 O1 相同，網頁版把「請繼續觀賞」排在第 2 排。
  - (B) 網頁版畫面用的不是 HTML 的快取：網頁版載入後另外送 1 個查詢，回應的順序不同。omniplay 只讀 HTML 的快取。
- 3 份網頁版紀錄中，「請繼續觀賞」都在第 2 排，第 1 排每次不同（第 3 節）。這比較像 (A) 的固定規則，或 (B) 的回應每次重排第 1 排。**[不確定]**
- 要先觀察（第 4 節）。觀察前不改程式。

## 2. 第 1 項：omniplay 的處理順序

| 步驟 | 位置 | 順序的處理 |
|---|---|---|
| 讀快取 | `src/catalog_pinot.rs` 388～395 行（`from_graphql`） | `ROOT_QUERY` → `pinotBrowsePage(...)` → `sections(...)` |
| 解析區塊 | `src/catalog_pinot.rs` 501～522 行（`parse_sections`） | 照 `edges` 的順序逐一 `push`。主打區是 `Billboard`，其他種類是 `Other`，都保留位置 |
| 接上 `FetchMoreSections` | `src/catalog.rs` 694 行 | `sections.extend(...)`，接在快取的區塊後面 |
| 編名次 | `src/catalog.rs` 706 行 | `rank` 是區塊的序號（`enumerate`） |
| 篩選 | `src/catalog.rs` 716 行 | 只留有片子、list id 沒有重複的排。主打區、`Other`、沒有片子的排不列，但不改其他排的先後 |
| 首頁快取 | `src/catalog.rs` 550～567 行（`home`） | 照 `fetch_home_pinot` 的順序，不排序 |
| `catalog home` | `src/bin/omniplay/commands/catalog.rs` 71～76 行 | 照順序印 |
| `browse` | `src/browse.rs` 1886 行（`set_rows`） | 依 `rank` 排序，結果和區塊順序相同 |

- 全部程式中，沒有依 `context`（例如 `continueWatching`）移動排的地方。`rg 'continueWatching'` 的結果只用來找這 1 排（播放後重取、進度 log），不改位置。
- 快取的區塊在 `FetchMoreSections` 的區塊之前。第 1、2 排都在網頁版捲動前的 7 排內，所以不是 2 批接起來的問題。
- 篩選會讓之後的排往前移（例如網頁版第 6 排「沒有名稱」的排，omniplay 可能略過了）。這只影響第 6 排之後，不會讓第 1、2 排對調。

## 3. 第 2 項：快取的順序和網頁版畫面

網頁版 3 次的前 2 排（`docs/qa/TD-NF-HOME-PINOT.md` 第 1、2 次，`docs/qa/DEF-NF-PINOT-FETCHMORE.md`）：

| 紀錄 | 網頁版第 1 排 | 網頁版第 2 排 | omniplay 第 1、2 排 | omniplay 的來源 |
|---|---|---|---|---|
| TD-NF-HOME-PINOT 第 1 次 | 室友同樂夜首選 | 請繼續觀賞 | 接下來就看這部、請繼續觀賞 | `loco` |
| TD-NF-HOME-PINOT 第 2 次 | 想進入冬眠模式了嗎？（W1）、重新回味（W2） | 請繼續觀賞 | 接下來就看這部、請繼續觀賞 | `loco`（Pinot 失敗） |
| DEF-NF-PINOT-FETCHMORE | 重新回味 | 請繼續觀賞 | 請繼續觀賞、重新回味 | Pinot 快取 |

- 網頁版的「請繼續觀賞」每次都在第 2 排，第 1 排在 3 次中有 3 種。
- omniplay 只有 1 次用 Pinot 的紀錄。這次「請繼續觀賞」在第 1 排。
- fixture `tests/fixtures/pinot/browse.html` 是照結構自己寫的假資料（`393db197`），區塊順序不是證據。
- 程式查不出來的部分：
  - 網頁版的快取中，`sections.edges` 的順序。
  - 網頁版載入後，有沒有另外送讀首頁區塊的 GraphQL 查詢（不是 `FetchMoreSections`），畫面是不是用它的回應。
  - 區塊物件有沒有決定位置的欄位。omniplay 只讀 `__typename`、`id`、`displayString`、`entities`、`loggingData`、`eventListeners`，其他 key 沒有記錄。

## 4. 觀察項目（交 pm 列進 NF-OBS-NEXT）

網頁版，不播放，不用 omniplay。開首頁 1 次，捲動前讀。不記 id、cursor、URL、cookie。

1. **快取的順序：** `netflix.reactContext.models.graphql.data` → `ROOT_QUERY` → `pinotBrowsePage(...)` → `sections(...)` 的 `edges`。前 5 個區塊各記：
   - `node` 的 `__typename`（`__ref` 時記鍵的型別部分）。
   - `displayString`。
   - `node` 的 key 名稱（刪掉參數）。
2. **畫面的順序：** 同一次載入，畫面上前 5 排的名稱。
3. **載入時的查詢：** 從開頁到畫面出現，GraphQL 請求的 `operationName` 清單，依時間排序。每個記回應有沒有 `data.page.sections` 或其他含 `sections` 的路徑。
4. **第 3 項有讀區塊的查詢時：** 它的回應前 5 個區塊的 `__typename` 與 `displayString`，記法同第 1 項。
5. 重開首頁 1 次，重做第 1、2 項，看第 1 排是否改變，快取的順序是否也改變。

判讀：

| 第 1 項和第 2 項 | 第 3、4 項 | 結論 |
|---|---|---|
| 順序不同（「請繼續觀賞」在快取第 1 個，畫面第 2 排） | 沒有讀區塊的查詢 | (A)：網頁版在畫面上重排。用第 1 項的 key 找規則 |
| 順序不同 | 有，第 4 項的順序和畫面相同 | (B)：畫面用查詢的回應 |
| 順序相同（快取也是「請繼續觀賞」在第 2 個） | 不限 | omniplay 拿到的快取和網頁版不同。比對 `GET /browse` 的 header 與 cookie（同 DEF-NF-WEB-ORDER 的根因） |

## 5. 修正建議（交 lead 決定）

- 觀察前：不改程式。目前的順序照服務給的快取，不是 omniplay 自己的錯誤。
- 結果是 (A)：照第 1 項找到的欄位重排。如果找不到欄位，只看到「請繼續觀賞」固定在第 2 排，由 lead 決定是否照網頁版的位置處理。例如：快取第 1 個是 `continueWatching` 時，移到第 2 個。這是推測的規則，要在 `docs/catalog/api.md` 2.1 節標 **[不確定]**。
- 結果是 (B)：改成送同一個查詢（persisted query 的 `id` 與 `version` 照觀察），快取只在查詢失敗時用。Scope：`src/catalog_pinot.rs`、`src/catalog.rs`、`docs/catalog/api.md`。
- 結果是快取不同：triage 再比對 `GET /browse` 的請求，寫修正交接單。
- 另：第 6 排之後的名次位移（第 2 節最後 1 項）要另外查。觀察時可以一起記網頁版「沒有名稱」的排的 `__typename`。

## 6. 2026-12-19：觀察結果與 `GET /browse` 的比對

交接單：`wt/lead-build/obs1219-lead.md` 第 1 項。觀察：`docs/qa/NF-OBS-1219.md` 第 35 項。

### 6.1 觀察的判讀

- 網頁版的快取：第 1 個區塊是主打區（`PinotSingleItemSection`），第 2 個是一般的排，第 3 個是「請繼續觀賞」。去掉主打區後，「請繼續觀賞」是第 2 排，和畫面相同。重開 1 次，前 4 個區塊的順序不變。
- 載入時沒有讀區塊的 GraphQL 查詢。所以 (A)、(B) 都不是。
- 結論是第 4 節判讀表第 3 列：omniplay 拿到的快取和網頁版不同。omniplay 的解析不改順序（第 2 節），而 2026-12-18 O1 的第 1 排是「請繼續觀賞」。
- 2026-12-18 的 W1、O1、W2 在 2 分鐘內完成，第 3～5 排相同。所以不是時間差，也不是不同的設定檔。

### 6.2 omniplay 的 `GET /browse`（程式）

- 送出的位置：`src/catalog.rs` 357～360 行（`UreqHttp::browse`，Pinot 的首頁）與 `src/msl.rs` 206～207 行（`Site::fetch_from`，啟動時讀 `/browse`）。2 個請求相同。
- `pinot_page`（`src/catalog.rs` 610 行）先用啟動時讀的頁。頁太舊或設定檔不同時，才再讀 1 次。

| 項目 | omniplay | 網頁版（已知的部分） |
|---|---|---|
| URL | `https://www.netflix.com/browse`，沒有參數（`src/msl.rs` 20 行） | 待觀察 |
| `User-Agent` | `Mozilla/5.0 (X11; Linux x86_64) … Chrome/108.0.0.0 Safari/537.36`（`src/msl.rs` 18 行） | 測試瀏覽器是 Chrome 156（`docs/qa/D0.md` 45 行），UA 是 `Chrome/156.0.0.0` |
| `Accept` | `*/*`（ureq 自己加） | 待觀察（瀏覽器開頁一般是 `text/html,…`） |
| `Accept-Encoding` | `gzip`（ureq 的 gzip 功能自己加） | 待觀察 |
| `Accept-Language` | 沒有送 | 待觀察 |
| `Upgrade-Insecure-Requests`、`sec-ch-ua*`、`sec-fetch-*` | 沒有送（決定 56 不送 `sec-ch-ua*`、`sec-fetch-*`） | 待觀察 |
| cookie 名稱 | `NetflixId`、`SecureNetflixId`、`nfvdid`（有存才送）（`src/msl.rs` 89～95 行） | 待觀察。瀏覽器通常有更多 cookie |

- 差異最大的是 `User-Agent`：omniplay 宣稱的 Chrome 版本比測試瀏覽器舊 48 版。服務可能依瀏覽器版本給不同的首頁版本或 A/B 分組。**[推論]**
- 其次是 cookie：omniplay 只送 3 個。網頁版其他 cookie 可能帶 A/B 分組或上次的狀態。**[推論]**
- `Accept-Language` 在搜尋不影響順序（`docs/triage/DEF-NF-WEB-ORDER.md` 11.5 節），首頁是否相同沒有證據。

### 6.3 觀察項目（交 pm 列進 NF-OBS-NEXT，lead 發租約）

網頁版，不播放。點卡片時只點資訊區或展開鍵，不點海報（lead 的規則）。只記名稱與非機密的值，不記 cookie 的值、id、URL 中的 id。

1. **網頁版的 `GET /browse`：** 開首頁 1 次，從 `Network.requestWillBeSent` 與 `requestWillBeSentExtraInfo` 記：
   - URL 的參數名稱（沒有參數時記「沒有」）。
   - header 名稱。下列 header 記值：`user-agent`、`accept`、`accept-language`、`accept-encoding`、`upgrade-insecure-requests`、`sec-ch-ua`、`sec-ch-ua-mobile`、`sec-ch-ua-platform`、`sec-fetch-dest`、`sec-fetch-mode`、`sec-fetch-site`、`sec-fetch-user`。
   - `cookie` 只記名稱，依字母排序。
   - 有沒有轉址（狀態碼與次數）。
2. **UA 的試驗：** 同一個測試瀏覽器用 CDP `Network.setUserAgentOverride`，UA 設成 omniplay 的值（6.2 節）。重開首頁，記快取的前 5 個區塊（記法同第 4 節第 1 項）與畫面的前 5 排。做完把 UA 改回原值，再開 1 次首頁，記同樣的項目。
3. **同時比對：** 在第 2 項的前後 5 分鐘內，qa 用 omniplay 讀 1 次首頁。
   - 指令同 2026-12-18 的 O1。
   - 記前 5 排的名稱與第 1 排的 `context`。

判讀：

| 結果 | 結論 |
|---|---|
| 第 2 項用 omniplay 的 UA 時，「請繼續觀賞」在第 1 個排區塊，改回後在第 2 個 | 根因是 `User-Agent` 的版本。照 6.4 節的做法 1 |
| 第 2 項 2 種 UA 都是第 2 個，第 3 項 omniplay 仍是第 1 排 | 不是 UA。比對第 1 項的 header 與 cookie 名稱，triage 再寫做法 |
| 第 3 項 omniplay 也是第 2 排 | 現在 2 邊相同。pm 判定是否結案 |

### 6.4 修正方向（觀察後由 lead 決定）

1. **根因是 UA：** `src/msl.rs` 的 `UA` 改成目前的 Chrome 版本（Linux x86_64，決定 56 的範圍）。這個常數也用在 MSL、license、海報、搜尋的請求（`src/msl.rs` 334 行，`src/catalog.rs`、`src/catalog_gql.rs`、`src/poster.rs`）。所以要做播放的回歸（qa 實測 1 部 Netflix 片），不只看首頁。版本之後要定期更新，更新的規則由 lead 決定。
2. **根因是其他 header：** 只在 `GET /browse` 加網頁版有、而且不違反決定 56 的 header（例如 `Accept`、`Accept-Language`、`Upgrade-Insecure-Requests`）。`sec-ch-ua*`、`sec-fetch-*` 照決定 56 不送。
3. **根因是 cookie：** omniplay 的登入流程只存 3 個 cookie。要多存哪些，lead 依觀察決定，並更新 `handoff/CREDENTIALS.md`。
