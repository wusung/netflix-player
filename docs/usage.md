# omniplay 使用說明

本文件說明 main 目前已有的功能。專案有 2 個執行檔：

| 執行檔 | 用途 |
|---|---|
| `omniplay` | 圖形播放器。登入、播放、瀏覽目錄、查詢目錄。 |
| `nfpoc` | 開發用的 POC 指令，見 1.6 節。release 不安裝這個執行檔。 |

文件中的服務名稱只用文字表示，不附商標或 logo。

## 1. 安裝與執行檔位置

### 1.1 需要的元件

- Google Chrome 的 Widevine CDM。程式讀取這個固定路徑：`/opt/google/chrome/WidevineCdm/_platform_specific/linux_x64/libwidevinecdm.so`。
- Rust 工具鏈（`cargo`）。只有自己建置時需要。

### 1.2 自己建置

1. 在 repo 根目錄執行 `cargo build --release`。
2. 確認產物在下列路徑：
   - `./target/release/omniplay`
   - `./target/release/nfpoc`

#### Windows 版

Windows 版只能建置，不能使用。`omniplay.exe` 只印說明（`--help`）。其他指令印 1 行「此平台不支援」，再以結束碼 1 結束。`nfpoc.exe` 的每個指令都一樣。Windows 版不播放、不登入、不建立登入資料與私密檔。

- Windows 上建置：在 repo 根目錄執行 `cargo build --release --locked`。不需要 libav 與 pkg-config。
- Linux 上檢查：執行 `cargo check --target x86_64-pc-windows-gnu --all-targets`。先執行 `rustup target add x86_64-pc-windows-gnu`，再安裝 mingw-w64。
- GitHub Actions（`.github/workflows/build.yml`）：push 到 `main` 與每個 PR 都執行。Linux job 執行 build、test、clippy。Windows job 執行 build，把 `omniplay.exe` 上傳成 artifact，保留 7 天。

### 1.3 候選版與正式版

`tools/release.py rc` 出候選版時，把 `omniplay` 裝到 `~/.local/opt/omniplay/vX.Y.Z-rc.N/`。它也更新連結 `~/.local/bin/omniplay-rc`，指向最新的候選版。

正式版出版時，`tools/release.py promote` 更新連結 `~/.local/bin/omniplay`，指向正式版。

rc 與 promote 也安裝桌面項目與圖示（REQ-CLI-066）。共 7 個檔：

| 檔案 | 位置 |
|---|---|
| 桌面項目 | `$XDG_DATA_HOME/applications/omniplay.desktop` |
| 圖示（6 個尺寸） | `$XDG_DATA_HOME/icons/hicolor/<N>x<N>/apps/omniplay.png`，N 是 16、32、48、64、128、256 |

- 沒有設 `XDG_DATA_HOME` 時，位置是 `~/.local/share`。
- 桌面項目的 `Exec` 是 `~/.local/bin/omniplay` 的絕對路徑。
- 每次安裝都覆寫這 7 個檔，不改其他檔。
- 有 `gtk-update-icon-cache` 或 `update-desktop-database` 時，release.py 執行它們。沒有時略過。

omniplay 的每個視窗都設 app id `omniplay` 與圖示（REQ-CLI-065）。桌面環境依 app id 找上面的桌面項目與圖示。設 `NFVIEW_UI_LAYOUT=1` 時，開視窗時 log 印 1 行 `[ui] window app_id=omniplay icon=128x128`。

圖示的原稿在 `docs/brand/orbit/blue/`。原稿改了以後，執行 `tools/brand_icons.sh` 重新產生 `assets/icons/` 的 PNG，再 commit。

本文件的指令都寫成 `omniplay`。用候選版時，改用 `omniplay-rc`。

注意：

- 0.3.x 以前的版本裝在 `~/.local/opt/omniplay/` 以外的舊目錄。release.py 不搬、不刪這些版本。
- 0.4.0 的舊指令已移除。安裝 0.5.0 以後的版本時，release.py 刪除 `~/.local/bin/` 中 0.4.0 留下的 4 個舊指令檔。同名但不是 release.py 產生的檔案不刪，release.py 印 1 行警告。
- 一律用 `omniplay` 與 `omniplay-rc`。

### 1.4 程式使用的目錄

| 目錄 | 內容 |
|---|---|
| `~/.config/omniplay/netflix/` | 登入 cookie（`cookies.json`）與播放連線的資料。如果有設定 `XDG_CONFIG_HOME`，改用 `$XDG_CONFIG_HOME/omniplay/netflix/`。 |
| `~/.local/share/omniplay/cdm/` | CDM 的裝置資料。如果有設定 `XDG_DATA_HOME`，改用 `$XDG_DATA_HOME/omniplay/cdm/`。 |
| `~/.cache/omniplay/posters/` | 海報快取。如果有設定 `XDG_CACHE_HOME`，改用 `$XDG_CACHE_HOME/omniplay/posters/`。 |
| `~/.cache/omniplay/catalog/` | 目錄快取（見 4.10 節）。如果有設定 `XDG_CACHE_HOME`，改用 `$XDG_CACHE_HOME/omniplay/catalog/`。 |

注意：`~/.config/omniplay/netflix/` 的檔案有登入資料。不可把這個目錄的檔案傳給別人，也不可貼到 issue 或 log。

#### 舊目錄的搬移

舊版用 `nfplay` 與 `nfview` 的目錄名稱。`omniplay` 第 1 次用到設定或資料目錄時，把舊目錄搬到新名稱。搬移只做 1 次。對照如下：

| 舊目錄 | 新目錄 |
|---|---|
| `~/.config/nfview/` | `~/.config/omniplay/` |
| `~/.config/nfplay/` | `~/.config/omniplay/netflix/` |
| `~/.local/share/nfplay/` | `~/.local/share/omniplay/` |

規則：

- 程式依表格的順序處理。
- 新目錄不存在、舊目錄是真的目錄時，程式才搬移。
- 程式用 `rename` 改目錄名稱。程式不複製檔案，不讀檔案內容。檔案權限不變。
- 搬移後，程式在舊目錄的位置建 1 個符號連結，指向新目錄。舊版的執行檔經這個連結讀到同樣的檔案，不用重新登入。
- 搬移成功時，stderr 印出 `migrate <config|netflix|data> ok`。
- 新舊目錄都存在時，程式用新目錄，不合併。stderr 印出 1 行 `reason=both-exist` 的警告。
- `rename` 失敗時（例如沒有寫入權限），程式用舊目錄。stderr 印出 1 行 `reason=rename-failed` 的警告。下次執行時，程式再搬 1 次。
- `--help` 與參數錯誤不觸發搬移。
- 快取目錄 `~/.cache/nfview/` 不搬。程式不讀也不刪舊的海報快取 `~/.cache/nfview/posters/`。
- `nfpoc` 不搬移。新目錄存在時，`nfpoc` 用新目錄。只有舊目錄存在時，`nfpoc` 用舊目錄。
- 有設定 `XDG_CONFIG_HOME` 或 `XDG_DATA_HOME` 時，表格的 `~/.config` 與 `~/.local/share` 改成這 2 個變數的值。

### 1.5 指令清單

執行 `omniplay --help` 或 `omniplay help` 列出 `omniplay` 的指令。說明印在 stdout，結束碼是 0。說明分 2 段：第 1 段是使用者指令，第 2 段「開發用」是開發測試的指令。輸出如下：

```
usage: omniplay [command]
  (no command) [--fake <dir>]  browse window, same as browse
  browse [--fake <dir>]  browse window: home, details, seasons, search (same as no command)
  login <service> [--from-browser]  log in (services: netflix, disney; disney --from-browser: paste the web refresh token)
  play <url|id>  play a title in the window (Netflix /watch/<id> or /title/<id> URL, or a Netflix id; Disney+ /browse/entity-<id> or /play/<id> URL, or entity-<id>)

開發用 (development):
  catalog <home|details|seasons|episodes|search|continue> [args]  Netflix catalog (B1)
  test-audio [secs]  Sintel audio: CDM decrypt -> libav AAC -> cpal
  test-index <video|audio> [n]  Sintel seek index: sidx, Range download, tfdt check
  test-play [secs]  Sintel 1080p video + audio, synced to the audio clock
  test-poster <url|file>...  poster fetch, decode, disk and memory cache (B2)
  test-seek [script]  engine only (no window): seek, audio track switch, end of stream
  test-subs [lang]  Sintel WebVTT: parse and print cues
  test-subs-render <file|lang> [--at secs] [--from secs]  draw subtitles in a window
  test-video [secs]  Sintel 1080p: CDM decode -> wgpu window
```

- `omniplay` 不加指令時，開啟瀏覽視窗，和 `omniplay browse` 相同。第 1 個參數是 `-` 開頭時（例如 `--fake <dir>`），參數都交給 `browse`。
- 指令不正確時，程式在 stderr 印出同樣的說明，結束碼是 1。

使用者指令是 `omniplay`（不加指令）、`omniplay browse`、`omniplay play`、`omniplay login`。名稱以 `test-` 開頭的指令用在開發測試，只播公開測試內容。

### 1.6 nfpoc

`nfpoc` 是開發用的執行檔，有 4 個 POC 指令。`nfpoc` 沒有 `--help`。不加指令、指令不正確，或少了必要的參數時，`nfpoc` 印出下列用法，結束碼是 1：

```
Error: usage: nfpoc test-license | test-decrypt <file> | probe <title-id|watch-url> | bench [cdm|ffmpeg|ffmpeg1] [frames]
```

| 指令 | 用途 |
|---|---|
| `test-license` | 用公開測試內容取得 license，列出可用的 key id。 |
| `test-decrypt <file>` | 用 CDM 解密本機的公開測試檔，印出成功與失敗的樣本數。 |
| `probe <title-id\|watch-url>` | 取得 Netflix 的影片資訊，列出選用的串流與第 1 個分段的 box 結構。要登入，不取得 license。 |
| `bench [cdm\|ffmpeg\|ffmpeg1] [frames]` | 用公開測試內容 Sintel 量測解碼速度。 |

### 1.7 GPU 與 Vulkan 驅動

`omniplay` 啟動時只載入顯示用 GPU 的 Vulkan 驅動，以減少記憶體用量。做法如下：

1. 程式讀 `/sys/class/drm/card*/device/boot_vga`，找出值是 `1` 的 GPU。
2. 程式讀這個 GPU 的 `vendor`，對應到驅動名稱：AMD（`0x1002`）是 `radeon`，Intel（`0x8086`）是 `intel`，NVIDIA（`0x10de`）是 `nvidia`。
3. 程式設定 `VK_LOADER_DRIVERS_SELECT=*<驅動名稱>*`。
4. 選到的驅動沒有可用的 GPU 時，程式清除這個設定，載入全部驅動。
5. 程式只用 Vulkan 畫圖。沒有可用的 Vulkan GPU 時，改用 GL。

stderr 的第 1 行是結果，例如：

```
gpu drivers=radeon reason=boot-vga-0x1002 vulkan=true
```

| `drivers=` | 意思 |
|---|---|
| 驅動名稱，例如 `radeon` | 只載入這個驅動 |
| `all` | 載入全部驅動。`reason=` 是原因：`no-boot-vga`（找不到顯示用 GPU）、`unknown-vendor-<id>`（沒有對應的驅動名稱）、`no-adapter-<名稱>`（選到的驅動沒有可用的 GPU） |
| `user` | 使用者已設定驅動變數。程式不改設定 |

`vulkan=false` 表示沒有可用的 Vulkan GPU。這時程式用 GL 畫圖。

程式設定的 `VK_LOADER_DRIVERS_SELECT` 也傳給它啟動的其他程式。其他程式是 `omniplay` 時，那個程式的 log 是 `drivers=user`。

要自己指定驅動時，啟動前設定下列任 1 個變數。有設定時，程式不改設定：

| 環境變數 | 例子 |
|---|---|
| `VK_LOADER_DRIVERS_SELECT` | `VK_LOADER_DRIVERS_SELECT='*nvidia*' omniplay` |
| `VK_DRIVER_FILES` | `VK_DRIVER_FILES=/usr/share/vulkan/icd.d/nvidia_icd.json omniplay` |
| `VK_ICD_FILENAMES` | 舊名稱，和 `VK_DRIVER_FILES` 相同 |

要指定 wgpu 的後端時，設定 `WGPU_BACKEND`，例如 `WGPU_BACKEND=gl omniplay`。有設定時，程式用這個值。

## 2. 登入

`omniplay play` 與 `omniplay browse` 用帳號的 cookie 連到服務。第一次使用前，先執行 `omniplay login netflix` 存入 cookie。

`omniplay login <服務>` 的服務有 `netflix` 與 `disney`。沒有給服務，或服務名稱不正確時，程式在 stderr 列出可用的服務，結束碼是 2。

`omniplay login netflix` 不開瀏覽器，也不問帳號密碼。它要求使用者從 Chrome 複製 3 個 cookie 的值。

1. 在 Chrome 登入 `https://www.netflix.com`。
2. 打開 DevTools，選「Application」>「Cookies」>`https://www.netflix.com`。
3. 在終端機執行 `omniplay login netflix`。
4. 在 `NetflixId:` 提示後貼上 `NetflixId` 的值，按 Enter。畫面不顯示輸入的內容。
5. 在 `SecureNetflixId:` 提示後貼上 `SecureNetflixId` 的值，按 Enter。畫面不顯示輸入的內容。
6. 在 `nfvdid (optional, Enter to skip):` 提示後貼上 `nfvdid` 的值。沒有這個值時，直接按 Enter。畫面不顯示輸入的內容。
7. 確認最後一行以 `OK: cookies accepted by netflix.com` 開頭。

結果：

- 程式把 cookie 存到 `~/.config/omniplay/netflix/cookies.json`，檔案權限是 600。
- 存檔後，程式用這些 cookie 連一次服務網站，確認 cookie 有效。
- 如果 `NetflixId` 或 `SecureNetflixId` 是空的，程式不存檔，印出 `NetflixId and SecureNetflixId are required`。

如果 cookie 過期，再執行一次 `omniplay login netflix`。

### 2.1 Disney+

`omniplay login disney` 不開瀏覽器。它在終端機問 email，再依服務的回應問密碼或 6 位數驗證碼。程式不從命令列參數或環境變數讀密碼。

密碼登入修好前，建議先用 `omniplay login disney --from-browser`。步驟見本節的「從瀏覽器帶入登入」。

1. 在終端機執行 `omniplay login disney`。
2. 在 `Email:` 提示後輸入帳號的 email，按 Enter。
3. 出現 `輸入密碼前，請先關閉輸入法（切到英文）。` 與 `Password:` 時，先關閉輸入法，再用打字輸入密碼，按 Enter。畫面不顯示輸入的內容。
4. 出現 `Disney+ sent a 6-digit code to your email.` 時，到信箱找服務寄來的 6 位數驗證碼。在 `Code:` 提示後輸入驗證碼，按 Enter。畫面不顯示輸入的內容。
5. 確認最後一行以 `OK: logged in.` 開頭。

結果：

- 程式把登入資料存到 `~/.config/omniplay/disney/login.json`。有設 `XDG_CONFIG_HOME` 時，位置是 `$XDG_CONFIG_HOME/omniplay/disney/login.json`。
- 目錄權限是 700，檔案權限是 600。
- 程式不印出 token、密碼與驗證碼。
- 播放器在 token 到期前 60 秒自動換新 token，並覆寫登入資料檔。

失敗時，程式在 stderr 印 1 行，結束碼是 1：

| 訊息 | 處理 |
|---|---|
| `需要在網頁版登入` | 服務要求人機驗證（例如 CAPTCHA）。程式不處理這個步驟，也不重試。用瀏覽器在網頁版登入。 |
| `Disney+: wrong email or password` | 確認 email 與密碼，再執行 1 次。 |
| `Disney+: wrong or expired code` | 再執行 1 次，輸入新的驗證碼。 |
| `Disney+: no account for this email` | 確認 email。 |
| `登入已失效。請執行 omniplay login disney 重新登入。` | 執行 `omniplay login disney`。 |
| `輸入中有特殊按鍵或非英數字元（可能是輸入法），已停止，沒有送出。關閉輸入法後，用打字重新輸入。` | 關閉輸入法（例如執行 `fcitx5-remote -c`），再執行 1 次。 |

- 密碼與驗證碼的輸入只接受英文字母、數字、空白與鍵盤上的符號（可列印的 ASCII）。可以用的按鍵：Enter 結束輸入，Backspace 刪掉最後 1 個字元，Ctrl-U 清除整行。
- 輸入中有 Esc、Tab、方向鍵、其他控制字元或中文字時，程式停止登入，不送出密碼。程式讀到 Enter 才停止，所以後面的字元不會進入 shell。訊息不印輸入的字元、字元數或位置。
- 按 Ctrl-C 取消登入。程式不送出密碼，印 `已取消，沒有送出。`，結束碼是 130。
- 程式照原樣送出密碼，不去掉前後的空白。密碼前後有空白時，程式在 stderr 印 `密碼前後有空白，照原樣送出。`。
- 登入失敗，要查原因時，設 `OMNIPLAY_DISNEY_DEBUG=1` 再登入 1 次：`OMNIPLAY_DISNEY_DEBUG=1 omniplay login disney`。程式對每個 API 請求在 stderr 印 1 行，開頭是 `[disney debug]`。這 1 行只有操作名稱、HTTP 狀態碼、錯誤碼、錯誤的欄位名稱、回應有沒有 token、token 的種類、token 有沒有更新、回應有沒有 `x-request-id`。`check` 那 1 行另外有 `operations=`，值是服務定義的操作名稱，例如 `operations=Login,OTP`。它不印 email、密碼、token、API 金鑰。可以把這幾行貼到 issue。

#### 從瀏覽器帶入登入（`--from-browser`）

`omniplay login disney --from-browser` 用網頁版的登入狀態登入。使用者先在 Chrome 登入網頁版，再把網頁版 SDK 的 refresh token 貼到終端機。程式只接受 refresh token，不接受 cookie。程式不從命令列參數或環境變數讀 token。

密碼登入修好前，建議先用 `--from-browser`。

token 的位置：

- 來源：`https://www.disneyplus.com` 的 Local storage。
- 鍵：`__bam_sdk_access--disney-svod-3d9324fc_prod`。登入後，網頁版 SDK 把 token 存在這個鍵。
- 欄位：值是 JSON。refresh token 在 `context.refreshToken`。token 的種類在 `context.accessTokenType`。
- 只複製 `context.refreshToken`。不要複製 `context` 的其他欄位或整個 JSON。
- 不要用 `DTCI-DISNEYPLUS.WEB-PROD.token` 這個鍵。服務不接受這個鍵的 refresh token。

用 Console 複製（建議）：

1. 在 Chrome 開 1 個無痕視窗（Ctrl+Shift+N）。
2. 開 `https://www.disneyplus.com`，登入。選設定檔，等畫面到首頁。
3. 按 F12，開 DevTools。
4. 切到「Console」分頁。
5. 輸入下面這行，按 Enter。值直接進剪貼簿，畫面不顯示值。

   ```
   (()=>{const v=JSON.parse(localStorage.getItem("__bam_sdk_access--disney-svod-3d9324fc_prod"));copy(v.context.refreshToken);return v.context.accessTokenType})()
   ```

   - 畫面顯示 `"Account"` 時，值已經在剪貼簿。接著做第 6 步。
   - 畫面顯示 `"Device"` 時，網頁版還沒有登入。回到第 2 步。不要貼上。
   - 如果顯示 `Cannot read properties of null`，表示這個鍵不存在。確認畫面已經到首頁，再執行 1 次。
   - 如果 Chrome 要求先輸入 `allow pasting`，照畫面的說明輸入。這是 Chrome 的保護機制。
6. 馬上在終端機執行 `omniplay login disney --from-browser`。複製後，不要重新整理網頁，也不要繼續使用網頁版。網頁版換新 token 時，剛複製的值會失效。
7. 在 `Refresh token:` 提示後貼上，按 Enter。畫面不顯示輸入的內容。
8. 確認最後一行以 `OK: logged in.` 開頭。
9. 直接關閉無痕視窗。不要按登出。

用 Application 分頁複製：

1. 照上面第 1～3 步。
2. 切到「Application」分頁。
3. 在左邊展開「Storage」>「Local storage」，點 `https://www.disneyplus.com`。找 `__bam_sdk_access--disney-svod-3d9324fc_prod` 這個鍵。
4. 點這個鍵。下方顯示 JSON 的樹狀結構。
5. 展開 `context`。確認 `accessTokenType` 是 `Account`。是 `Device` 時，網頁版還沒有登入。回到第 1 步。
6. 在 `context` 下的 `refreshToken` 的值上按右鍵，選「Copy value」。
7. 照上面第 6～9 步。

程式對輸入的處理：

- 程式去掉前後的空白與成對的引號（`"`）。從 Application 分頁複製的值可能有引號。
- 輸入是空的時，程式不送請求，印 `Disney+: 沒有輸入 refresh token，沒有送出。`。
- 輸入以 `{` 開頭時，程式不送請求，印 `Disney+: 只貼 refreshToken 的值，不要貼整個 JSON。沒有送出。`。
- 程式用 refresh token 換 1 次新的 token。成功時，程式才寫登入資料檔。檔案位置與權限和密碼登入相同。
- 換新失敗時，登入資料檔不變。程式印 `Disney+: 換新 token 失敗，登入資料沒有改變`，後面接服務回應的 HTTP 狀態碼或錯誤碼。結束碼是 1。
- 錯誤碼是 `token.service.invalid.grant` 時，貼上的 refresh token 已經失效。通常是複製後網頁版又換新了 1 次 token。回到網頁版，重新整理 1 次，再從第 5 步複製 1 次，馬上貼上。
- 新的 token 不是帳號的 token 時，表示瀏覽器還沒有登入。程式不存檔，印 `瀏覽器還沒有登入（token 不是帳號的）。在網頁版登入後，再複製 1 次 refreshToken。登入資料沒有改變。`。結束碼是 1。
- 按 Ctrl-C 取消。程式不送請求，結束碼是 130。

注意：

- token 的值不可截圖，也不可貼到終端機以外的地方。回報問題時，只寫訊息與錯誤碼。
- 程式換新 token 後，瀏覽器的舊 token 可能失效。網頁版可能要重新登入。在無痕視窗登入，複製後直接關閉視窗，可以避免兩邊互相登出。
- 不要在網頁版按登出。登出可能讓 omniplay 帶入的登入狀態也失效。
- 之後的換新和密碼登入相同。播放器在 token 到期前自動換新。

## 3. 播放

指令：

```
omniplay play <url|id>
omniplay play --fake
```

參數只有 1 個，可以用下列任一種：

- 影片 id，例如 `omniplay play 80000000`。
- Netflix 的網址，路徑有 `/watch/<id>` 或 `/title/<id>`，例如 `omniplay play https://www.netflix.com/watch/80000000`。
- `--fake`：播公開測試內容 Sintel，不連到服務，也不需要登入。用在開發測試，見第 9 節。
- Disney+ 的 id 或網址，見 3.2 節。

程式依參數選服務。只有數字時，程式當作 Netflix 的影片 id。Netflix 的網址時，程式取出 `/watch/` 或 `/title/` 後面的數字。程式不認得參數時，在 stderr 印 1 行錯誤，結束碼是 2。錯誤以 `無法播放：不認得的網址或 id：` 開頭。

參數數量不是 1 個，或參數是 `--fake` 以外的 `-` 開頭字串時，程式印出 `usage: omniplay play <url|id> | omniplay play --fake`。

播放流程：

1. 程式讀取登入資料，連到服務網站。
2. 程式建立播放連線，取得影片資訊與播放授權（license）。
3. 程式開啟視窗播放。影片最高 1080p。
4. 影片播完時，視窗停在最後一格畫面。按播放鍵重播，或關閉視窗。

`omniplay play` 不讀目錄，所以一律從頭播放。要從「繼續觀看」的位置開始，用 `omniplay browse`（見 4.1 節）。

### 3.1 觀看進度回報

播放時，程式把觀看進度回報給服務。服務的「繼續觀看」用這個位置。`omniplay play` 與 `omniplay browse` 都會回報。

- 程式取得播放授權後，才開始回報。沒有取得授權時（例如 E123），程式不回報。
- 播放中，程式每 60 秒回報 1 次。
- 暫停、跳轉、播完、結束播放時，程式立刻回報 1 次。
- 暫停超過 30 分鐘時，程式回報播放停止。再按播放鍵時，程式重新開始回報。
- 播完後按播放鍵重播時，程式從 0 秒開始一段新的回報。之後的暫停、跳轉、播完照常回報。重播不重新取得 license。
- 結束播放時，程式先送出回報，再歸還 license。程式最多等回報 3 秒，再歸還 license。
- 回報失敗時，程式在 log 寫 1 行紀錄，不重送。播放不中斷，畫面不顯示錯誤。
- `--fake` 模式只在 log 寫回報紀錄，不連到服務。

結束播放的方法：關閉視窗、按 `Q`、按 Ctrl-C，或送出 SIGTERM。每種方法都先歸還 license，再結束程式。

- 第 1 次按 Ctrl-C：程式停止播放，歸還 license，再結束。
- 歸還 license 期間按第 2 次：程式只顯示提示，繼續歸還 license，再結束。
- 第 3 次按 Ctrl-C：程式立刻結束，不等 license 歸還。只有程式卡住時才按第 3 次。
- `omniplay play`：從取得播放授權開始，到視窗關閉為止，第 2 次按 Ctrl-C 只顯示提示，第 3 次才立刻結束。重試中、重試失敗後的 `無法播放：` 畫面、播放畫面上的錯誤訊息（例如取得授權逾時）都照這個規則。
- `omniplay play`：取得播放授權之前（讀取登入資料、連到服務、建立播放連線），第 2 次按 Ctrl-C 就立刻結束。
- `omniplay browse`：在瀏覽頁與詳細頁，第 2 次按 Ctrl-C 就立刻結束。詳細頁顯示 `無法播放：` 訊息時也一樣。「準備播放…」與播放中，第 2 次只顯示提示。

### 3.2 Disney+

先執行 `omniplay login disney` 登入（見 2.1 節）。

參數可以用下列任一種：

- 片名的 id：`entity-<UUID>`，或只寫 UUID。例如 `omniplay play entity-00000000-0000-4000-8000-000000000001`。
- 網址：主機是 `disneyplus.com`，路徑有 `entity-<UUID>`（例如 `/browse/entity-<UUID>`），或 `/play/<UUID>`。

`/play/<UUID>` 一定要貼完整網址。只貼 UUID 時，程式把它當成片名的 id（`entity-<UUID>`），播放會失敗。片名的 id 與 `/browse/` 網址照網頁版播放按鈕的方式播放。程式先讀片名頁面的播放動作，再播放它指向的內容。影集播哪 1 集由服務決定，例如繼續觀看的那 1 集或第 1 集。頁面沒有播放動作時，程式顯示 `這個片名沒有播放動作。`，結束碼是 1。

播放流程：

1. 程式讀取登入資料。access token 快過期時，程式先換新的 token。
2. 程式確認帳號的方案沒有廣告。方案有廣告時，程式不送播放請求，顯示 `這個方案有廣告，目前不支援。`，結束碼是 1。
3. 程式取得播放網址與播放清單，選影片與音軌。影片最高 1280×720，只用 H.264。
4. 程式取得播放授權（license），開啟視窗播放。

音軌的選法：

- 程式只依語言與格式（聲道數）選音軌。
- 同語言、同格式有加密與不加密 2 條時，程式選加密的那條。

觀看進度回報：

- 開始播放、暫停、繼續播放、結束播放時，程式各回報 1 次。播放中每 30 秒回報 1 次。
- 同一次播放的回報都用同一個播放工作階段 id。
- 回報失敗時，程式在 log 寫 1 行紀錄，不重送。播放不中斷。
- 回報的欄位還沒有用真實帳號確認（研究文件 T10）。

結束播放時，程式送出結束的回報，在 log 寫 `license released`，再結束 CDM。服務沒有歸還 license 的請求。

錯誤訊息見 7.5 節。

結束碼：

| 結束碼 | 意思 |
|---|---|
| 0 | 正常播完或關閉視窗 |
| 1 | 發生錯誤 |
| 2 | 不認得的網址或 id（`omniplay play`） |
| 130 | 用 Ctrl-C 或 SIGTERM 結束 |

### 3.3 播放速度

控制列右邊有播放速度按鈕，位置在音軌與字幕按鈕和全螢幕按鈕之間。按這個按鈕或按 `S`，開啟播放速度選單。

- 選單有 5 個速度：0.5 倍、0.75 倍、1 倍、1.25 倍、1.5 倍。目前的速度前面有勾號。
- 選擇速度後，聲音與影片在 0.5 秒內改成新的速度。聲音的音高不變。
- 每次開始播放都是 1 倍。程式不記住上次的速度。
- 控制列的時間是片子的時間。1.5 倍時，實際 10 秒，時間前進 15 秒。
- 觀看進度回報的位置是片子的時間。回報間隔仍是實際的 60 秒（3.1 節）。
- 換速度時，程式不重新下載，也不重新取得 license。
- 每次換速度，log 印 1 行 `[player] speed=<速度> pos=<片子的時間> play=<實際播放時間>`。2 行之間，`pos` 的增加量除以 `play` 的增加量，就是前 1 行的速度。

## 4. 瀏覽

指令：

```
omniplay [--fake <dir>]
omniplay browse [--fake <dir>]
```

2 種寫法的結果相同。不加參數時，程式用登入的帳號讀取目錄，開啟瀏覽視窗。瀏覽視窗有下列頁面：

- 首頁：每個服務 1 個分區，每區有多排片名，例如繼續觀看與各分類。見 4.6 節。
- 詳細頁：開在首頁或搜尋頁的上方。有片名、簡介、年份、分級、播放鍵。影集另有選集。見 4.13 節。
- 搜尋頁：輸入片名（中文或英文），程式自動搜尋所有加入的服務。結果依服務分組。見 4.8 節。

在詳細頁按 Enter、按「播放」，或點一集，就在同一個視窗播放。開始播放前，畫面顯示「準備播放…」。這時按 Esc 取消。按 Esc 或「返回」結束播放後，視窗回到詳細頁。

電影播完時，播放畫面換成播完畫面。播完畫面是黑底，左上只有「返回瀏覽（Esc）」按鈕。規則如下：

- 程式不回到詳細頁，不自動播放其他片。播完畫面沒有時間上限。
- 播完畫面停留時，程式不釋放授權。這和暫停時相同。
- 按「返回瀏覽」、`Esc` 或 Enter，程式先釋放授權（log 有 `play end ... license released`），再回到開始播放前的畫面。
- 按 `Q`，程式先釋放授權，再結束。結束碼是 0。
- 其他按鍵沒有動作。播完畫面不能重播。要再看，回到詳細頁再播放。
- 影集的播完：還有下一集時，程式播放下一集（4.5 節）。最後一集播完時，程式釋放授權，回到詳細頁。

片子用它所屬服務的播放流程與 license 播放。Netflix 區的片子走 Netflix，Disney+ 區的片子走 Disney+。見 4.7 節。

### 4.1 從「繼續觀看」的位置開始

在 `omniplay browse` 開始播放時，程式從上次看到的位置（bookmark）開始。規則如下：

| 項目 | 開始位置 |
|---|---|
| 電影 | 詳細頁資料的 bookmark。詳細頁資料沒有 bookmark 時，用首頁項目（例如「繼續觀看」）的 bookmark。 |
| 影集的單集 | 這一集自己的 bookmark。程式不用影集項目的 bookmark，因為不確定它指的是哪一集。 |
| 沒有 bookmark | 從頭播放。 |
| bookmark 等於或超過看完門檻 | 從頭播放。電影與單集用同一個門檻。 |

看完門檻依片尾字幕開始的位置（credits）與影片長度（runtime）計算，單位是秒：

| 條件 | 看完門檻 |
|---|---|
| 有 credits，也有 runtime | credits − runtime ÷ 60。例如 credits 3330、runtime 3450，門檻是 3272.5。 |
| 有 credits，沒有 runtime | credits |
| 沒有 credits，有 runtime | runtime 的 90%。例如 runtime 3480，門檻是 3132。 |
| 沒有 credits，也沒有 runtime | 沒有門檻。程式從 bookmark 開始。 |

- bookmark 超過影片長度時，程式從影片結束前 0.5 秒開始。
- 播放時，程式回報觀看進度，見 3.1 節。

### 4.2 `--fake <dir>`

`--fake <dir>` 從 `<dir>` 的 JSON 檔讀取假目錄，不連到服務。Netflix 分區的每部片都播公開測試內容 Sintel。Disney+ 分區的每部片都播公開測試內容 Axinom cbcs（和 `test-hls cbcs` 相同）。這個模式不需要登入。

`<dir>` 有 `disney-home.json` 時，首頁多 1 個 Disney+ 分區，不看登入資料。Disney+ 的假片名在 `disney-titles.json`，由 `gen-disney.py` 產生。`<dir>` 沒有 `disney-home.json` 時，首頁只有 Netflix 分區。

假目錄的片名與單集可以有 `bookmark_s`、`credits_offset_s`、`runtime_s` 欄位，用來測試開始位置。repo 附的假目錄在 `tests/fixtures/browse`：

```
omniplay browse --fake tests/fixtures/browse
```

#### 假資料模式的狀態檔

`--fake` 的指令（`browse --fake`、`play --fake`）與所有 `test-*` 指令使用假資料模式（REQ-CLI-063）。這些指令不讀、不寫真實的狀態檔。

| 狀態 | 真實的位置 | 假資料模式的位置 |
|---|---|---|
| 服務設定檔 `services.json`、播放設定 `settings.json` | `$XDG_CONFIG_HOME/omniplay/` | `$XDG_CONFIG_HOME/omniplay/fake/` |
| CDM 狀態 | `$XDG_DATA_HOME/omniplay/cdm` | `$XDG_DATA_HOME/omniplay/fake/cdm` |
| 目錄快取 | `$XDG_CACHE_HOME/omniplay/catalog` | `$XDG_CACHE_HOME/omniplay/fake/catalog` |
| 海報快取 | `$XDG_CACHE_HOME/omniplay/posters` | `$XDG_CACHE_HOME/omniplay/fake/posters`。有 `--cache-dir <dir>` 時用 `<dir>`。 |
| 登入資料檔（只看修改時間，見 4.10 節） | `$XDG_CONFIG_HOME/omniplay/netflix/cookies.json`、`$XDG_CONFIG_HOME/omniplay/disney/login.json` | `$XDG_CONFIG_HOME/omniplay/fake/netflix/cookies.json`、`$XDG_CONFIG_HOME/omniplay/fake/disney/login.json` |

- 檔名、格式、權限與寫法和真實的檔相同。
- 假資料模式不移動舊的 `nfview`、`nfplay` 目錄。
- 啟動時，stderr 印 1 行 `[fake] state dir=<目錄> cdm=<目錄> cache=<目錄>`。
- 要從乾淨的狀態測試時，刪除 `$XDG_CONFIG_HOME/omniplay/fake/`。
- 測試時仍然設暫時的 `HOME`、`XDG_CONFIG_HOME`、`XDG_DATA_HOME` 與 `XDG_CACHE_HOME`。

### 4.3 其他參數

`omniplay browse` 也接受下列參數。`omniplay help` 沒有列出這些參數。

| 參數 | 用途 |
|---|---|
| `--cache-dir <dir>` | 海報快取改存到 `<dir>` |
| `--fake-delay-ms <n>` | 假目錄每次讀取前等 `<n>` 毫秒。必須和 `--fake` 一起用。 |
| `--fake-fail [<服務>.]<op>:<from_s>:<to_s>` | 在指定時段讓假目錄的讀取失敗。`<op>` 可用 `home`、`row`、`details`、`seasons`、`episodes`、`search`、`continue`、`all`。`<服務>` 可用 `netflix`、`disney`，省略時是 `netflix`。必須和 `--fake` 一起用，可以重複。 |

- `--fake-delay-ms` 只作用在 Netflix 的假目錄。
- `--fake-fail` 依 `<服務>` 作用在該服務的假目錄。例如 `disney.search:0:60` 讓 Disney+ 假目錄的搜尋在前 60 秒失敗。
- `<dir>/config.json` 的 `fail` 清單用同樣的 `op` 寫法，例如 `{"op": "disney.search", "from_s": 0, "to_s": 60}`。
- 開發測試用的環境變數 `NFVIEW_INJECT_NET_ERR` 設 `catalog.<服務>` 範圍時，該服務的目錄讀取失敗。見 4.8 節。
- 開發測試用的環境變數 `NFVIEW_INJECT_NET_DELAY` 讓 1 個服務的目錄讀取變慢。見 4.6 節。

### 4.4 `omniplay catalog`

`omniplay catalog` 不開視窗。它用登入的帳號讀取目錄，把結果印成文字。程式的用法字串如下：

```
usage: omniplay catalog home [rows] [per_row] | details <id> | seasons <show_id> | episodes <season_id> [from] | search <term> [from] | continue | row <list_id> [from]
```

`omniplay help` 沒有列出 `row` 子指令。程式支援這個子指令。

### 4.5 選集與下一集

在 `omniplay browse` 中播放影集的一集時，播放畫面多了下列功能。播放電影時沒有這些功能。用 `omniplay play` 與 `test-*` 指令播放時也沒有。

| 功能 | 說明 |
|---|---|
| 「選集」按鈕 | 在控制列。按下後開啟選集面板。面板列出這一季的每一集：集數、集名、長度。正在播放的集標示「（播放中）」。點一集就播放那一集。 |
| 「下一集」按鈕 | 在控制列。按下後播放下一集。最後一集沒有這個按鈕。 |
| 倒數 | 播放到片尾位置時，畫面右下出現「觀看片尾（W）」與「下一集 5（Enter）」。倒數 5 秒後，程式播放下一集。暫停或開啟選集面板時，倒數停止。關閉面板後，倒數從剩下的秒數繼續。 |
| 還在觀看嗎 | 同一部影集連續播放 3 集（第 1 集可以是手動開始的），而且這 3 集中沒有按鍵或滑鼠操作時，第 3 集到片尾位置不倒數。影片暫停，畫面顯示「還在觀看嗎？」與「繼續播放」、「返回」。 |

- 下一集是這一季的下一集。這一季的最後一集之後，下一集是下一季的第 1 集。程式先讀取下一季的集清單，再播放。
- 選集面板只列出目前這一季。要看其他季，回到詳細頁選擇。
- 片尾位置用服務資料的片尾位置（credits）。沒有片尾位置時，不倒數。這一集播完後，程式播放下一集。「還在觀看嗎」的條件成立時，播完後先顯示「還在觀看嗎？」。
- 最後一集沒有下一集，不倒數。播完後，程式釋放授權，回到詳細頁。
- 換集時，程式先結束目前這一集並釋放授權（log 有 `license released`），再開始下一集。
- 換集時，視窗與全螢幕狀態不變，不回到詳細頁。換集期間畫面是黑底，顯示下一集的集名與「準備播放下一集…　Esc：取消」。
- 下一集無法開始時，畫面顯示「無法播放：<原因>」與「重試」、「返回」。
- 換集期間按 `Esc` 或選「返回」，程式取消下一集，離開全螢幕，回到詳細頁。
- 按「觀看片尾」，倒數取消。這一集播到結束，畫面停在最後一格。往回跳到片尾位置之前，倒數取消。之後再播到片尾位置，倒數重新開始。
- 「還在觀看嗎」選「繼續播放」，程式播放下一集，計數從 0 重新開始。選「返回」，播放器離開全螢幕，回到詳細頁。

#### 換集時沿用音軌與字幕

換到下一集時，下一集沿用目前這一集的音軌語言與字幕設定（REQ-PLAY-063）。Netflix 與 Disney+ 都適用。

- 適用的換集方式：倒數結束、「下一集」按鈕、`N`、選集面板、「還在觀看嗎」的「繼續播放」。
- 從詳細頁開始播放時不沿用。音軌與字幕照預設規則選。
- 音軌：程式用語言代碼比對，不用清單的順序。下一集沒有這個語言時，照預設規則選音軌。
- 字幕：目前字幕關閉時，下一集也關閉。強制字幕照常顯示。目前開著字幕時，下一集選同一種語言。下一集沒有這個語言時，照預設規則選字幕（`--sub-lang`）。
- 沿用的字幕語言優先於 `--sub-lang` 與 `OMNIPLAY_SUB_LANG`。
- 每次換集，log 有 1 行 `next tracks audio=<語言> audio_match=<yes 或 no> subs=<語言 或 off> subs_match=<yes 或 no>`。

`--fake tests/fixtures/browse` 有一部測試影集「接力測試影集」（`titles-ux-next.json`）：2 季，每季 4 集，片尾位置都在第 20 秒。在搜尋頁輸入「接力」可以找到。

另一部測試影集「音軌測試影集」（`titles-next-audio.json`）：1 季 4 集，片尾位置都在第 20 秒。每集播放公開測試內容 Angel One，有 5 種音軌語言（en、es、fr、it、de）。在搜尋頁輸入「音軌」可以找到。

#### 跳過片頭

在 `omniplay browse` 中播放電影或影集的一集時，播放位置在片頭之間，畫面右下出現「跳過片頭（Enter）」按鈕（REQ-UX-030）。

- 點按鈕或按 Enter，播放器跳到片頭結束的位置。按鈕消失。
- 不點時，播放到片頭結束的位置，按鈕消失。
- 往回跳到片頭之間，按鈕再出現。
- 選集面板、片尾的倒數、「還在觀看嗎？」或音軌與字幕面板開啟時，按鈕不顯示。這時 Enter 照這些畫面的動作。
- 按鈕沒有顯示時，Enter 的動作和以前相同。
- 片頭位置來自服務的資料。Netflix 與 Disney+ 目前沒有提供片頭位置，所以不顯示按鈕。用 `omniplay play` 與 `test-*` 指令播放時也不顯示。
- 播放開始時，log 有 1 行 `[ui] skip intro: <開始>-<結束>s`。沒有片頭位置時是 `[ui] skip intro: (none)`。
- 設 `NFVIEW_UI_LAYOUT=1` 時，按鈕出現時 log 印 `[ui] t=<秒> skip intro show=<播放位置>`。按鈕消失時印 `[ui] t=<秒> skip intro hide=<播放位置> reason=<原因>`。原因是 `end`（播到片頭結束）、`skip`（按了按鈕或 Enter）、`seek`（往回跳到片頭之前）或 `none`（沒有播放位置，例如播放錯誤）。
- 跳轉的 log 是 `seek via=skip-intro-Enter` 或 `seek via=skip-intro-click`。

假目錄的片頭位置寫在片名或單集的 `intro_s` 欄位，格式是 `[開始, 結束]`，單位是秒，例如 `"intro_s": [10, 40]`。開始要小於結束，否則程式當作沒有片頭位置。`--fake tests/fixtures/browse` 的測試片在 `titles-ux-skip.json`，在搜尋頁輸入「片頭測試」可以找到：

- 「片頭測試電影」：片頭在第 10～40 秒。
- 「片頭測試電影 沒有片頭」：沒有片頭位置。
- 「片頭測試影集」：第 1 集的片頭在第 10～40 秒，第 2 集沒有片頭位置。

### 4.6 首頁分區

首頁依服務分區。規則如下：

- 每個加入的服務有 1 個分區。分區順序固定：Netflix 在前，Disney+ 在後。
- 分區標題是服務名稱的純文字：`Netflix`、`Disney+`。標題顏色和其他介面文字相同。沒有 logo、圖示或品牌配色。
- Netflix 一定加入。Disney+ 在登入資料檔存在時加入（見 2.1 節）。程式只檢查檔案是否存在，不讀內容。
- 每個分區各自載入。先載完的分區先顯示。還沒載完的分區顯示「載入中…」。
- 1 個分區載入失敗時，只有這個分區顯示錯誤與「重試」按鈕。其他分區照常使用。按 `F5` 或「重試」，程式重新讀取失敗的分區。
- 同一部片在 2 個服務都有時，程式不合併。2 個分區各有 1 個片名。
- 上方向鍵與下方向鍵在所有分區的排之間移動，可以跨過分區。
- 搜尋頁搜尋所有加入的服務。見 4.8 節。
- Disney+ 的片名可以開詳細頁，看季與集，也可以播放。見 4.7 節。

測試分區各自載入時，用環境變數 `NFVIEW_INJECT_NET_DELAY` 讓 1 個服務的目錄讀取變慢：

```
NFVIEW_INJECT_NET_DELAY=0:30:10000:catalog.disney tools/headless.sh ./target/release/omniplay browse --fake tests/fixtures/browse
```

- 格式是 `<開始秒數>:<持續秒數>:<毫秒>:<目標>`。秒數從程式啟動開始算。
- `<目標>` 可用 `catalog.netflix` 或 `catalog.disney`。
- 在這個時段內開始的讀取，先等指定的毫秒數，再送出。
- 上面的例子讓 Disney+ 的讀取在前 30 秒內各等 10 秒。Netflix 分區先出現，Disney+ 分區約 10 秒後出現。
- 格式錯誤時，程式印 1 行警告，不使用這個變數。

### 4.7 播放 Disney+ 的片子

在 Disney+ 分區的詳細頁按 Enter，或點一集，就在同一個視窗播放。流程和 `omniplay play` 的 Disney+ 播放相同（見 3.2 節）。

- 第 1 次播放 Disney+ 時，程式讀取公開的登入頁與設定檔。之後的播放用同一份資料，不再讀取。
- 連不上服務時，詳細頁底部顯示 `無法播放：無法連線到服務。請檢查網路後重新播放。`。詳細頁不關閉。再按 1 次播放，程式重新連線。
- 播放失敗時，詳細頁或播放畫面顯示錯誤訊息。訊息與處理見 7.5 節。登入失效時，執行 `omniplay login disney`。
- 按 Esc 或最後一集播完時，程式停止播放，回到點選前的詳細頁。log 有 `play end ... license released`。電影播完時，先顯示播完畫面（第 4 節開頭）。
- 控制列顯示目錄裡的片名、季與集。
- 開始播放時，log 有 1 行 `play service=<服務> id=<id>`。`<服務>` 是 `netflix` 或 `disney`。

目錄請求的地區（`region`）取自登入資料的 access token。token 裡沒有地區時，用 `US`。token 的欄位名稱還沒有用真實帳號確認，程式碼的清單在 `src/disney_catalog.rs` 的 `TOKEN_REGION_PATHS`。

### 4.8 搜尋

在搜尋頁輸入片名。停止輸入 0.3 秒後，程式搜尋所有加入的服務。規則如下：

- 程式同時對每個服務送出 1 個搜尋。每個服務的結果回來就顯示，不等其他服務。
- 結果依服務分組。組的順序和首頁分區相同：Netflix 在前，Disney+ 在後。
- 組的標題是服務名稱的純文字。沒有 logo、圖示或品牌配色。
- 同一部片在 2 個服務都有時，程式不合併。2 組各有 1 個片名。
- 還在搜尋的組顯示「搜尋中…」。沒有結果的組顯示「沒有結果」。
- 1 個服務的搜尋失敗時，其他組照常顯示。失敗的組顯示 `<服務> 搜尋失敗（<原因>）。按 F5 重試。` 與「重試」按鈕。按 `F5` 或「重試」，程式只重新搜尋失敗的服務。
- 改了搜尋詞時，舊搜尋詞的結果不顯示。
- 下方向鍵從輸入框移到第 1 個結果。方向鍵在結果之間移動，可以跨過組。在第 1 組的第 1 排按上方向鍵，回到輸入框。
- log 不記錄搜尋詞，只記錄字數。每個服務的結果有 1 行 `page=search ready service=<服務> ms=<耗時> count=<筆數>`。失敗時是 `error page=search service=<服務> ms=<耗時> retry (<原因>)`。

測試 1 個服務的搜尋失敗時，用環境變數 `NFVIEW_INJECT_NET_ERR`：

```
NFVIEW_INJECT_NET_ERR=0:60:catalog.disney tools/headless.sh ./target/release/omniplay browse --fake tests/fixtures/browse
```

- 格式是 `<開始秒數>:<持續秒數>:<範圍>`。秒數從程式啟動開始算。
- `catalog.disney` 讓 Disney+ 的目錄讀取失敗，`catalog.netflix` 讓 Netflix 的目錄讀取失敗。`--fake` 與登入的帳號都有作用。
- 上面的例子在前 60 秒內，Disney+ 的讀取都失敗。首頁的 Disney+ 分區與搜尋的 Disney+ 組都顯示失敗。60 秒後按 `F5`，讀取成功。

### 4.9 設定檔

Netflix 與 Disney+ 都有設定檔。在瀏覽視窗選擇與切換設定檔。`--fake` 的 Disney+ 假目錄沒有設定檔，所以沒有選單，也沒有切換入口。

#### 第一次開啟

1. 程式讀取每個服務的設定檔清單。
2. 服務還沒有記住的設定檔時，程式顯示全畫面的設定檔選單。記住的設定檔已不在清單中時，也顯示選單。
3. 選單標題是服務名稱的純文字，例如 `Netflix 設定檔`。每個設定檔有頭像與名稱。沒有頭像時，顯示名稱的第 1 個字。有 PIN 的設定檔標示「PIN 鎖」，兒童設定檔標示「兒童」。
4. 用方向鍵移到設定檔，按 `Enter`。也可以用滑鼠點選。
5. 選完後，程式載入這個服務的分區。其他服務的分區不等這個選單。

- 2 個服務都要選擇時，程式依分區順序各顯示 1 次選單：先 Netflix，再 Disney+。清單回來的先後不影響順序。
- 逾時只對設定檔清單計時。1 個服務的設定檔清單 30 秒沒有回應時，程式用工作階段目前的設定檔載入這個分區。之後顯示下一個服務的選單。
- 切換到記住的設定檔時，程式不另外計時。這個請求由網路連線的逾時結束。切換失敗時，程式顯示這個服務的選單。
- 第一次的選單不能用 `Esc` 關閉。
- 程式把選定的設定檔 id 寫進服務設定檔 `services.json` 的 `profile` 欄位。檔案位置是 `~/.config/omniplay/services.json`，遵守 `XDG_CONFIG_HOME`。檔案只有 id，沒有名稱與 PIN。
- 下次開啟時，程式直接使用記住的設定檔，不顯示選單。記住的設定檔有 PIN 時，選單開啟這個設定檔的 PIN 輸入框。
- 讀不到設定檔清單時，程式不顯示選單，用登入工作階段目前的設定檔載入分區。

#### 切換設定檔

在首頁開啟切換選單。方法有 3 種：

- 按 `P`。選單屬於焦點所在分區的服務。
- 點頂端列的「設定檔 P」。
- 點分區標題旁的「設定檔：<名稱>　切換」。

選另一個設定檔後，程式只重新載入這個服務的分區。其他服務的分區不變。上一個設定檔的片名不再顯示。按 `Esc` 或「關閉」，設定檔不變。

#### PIN

選有 PIN 的設定檔時，畫面顯示 PIN 輸入框。

1. 用數字鍵輸入 PIN。輸入框只顯示遮罩字元 `●`。`Backspace` 刪除 1 個數字。
2. 按 `Enter` 或「確定」。
3. PIN 正確時，程式切換設定檔。
4. PIN 錯誤時，輸入框清空，顯示「PIN 錯誤。再輸入 1 次，或按「取消」。」。
5. 按 `Esc` 或「取消」，輸入框關閉，設定檔不變。

- PIN 只能在輸入框輸入。程式不從參數或環境變數讀 PIN。
- 程式不把 PIN 寫進 log、檔案或錯誤訊息。送出後，程式從記憶體清除 PIN。
- log 只用清單中的順序 `#<n>` 表示設定檔，不寫 id 與名稱。PIN 輸入框開啟時，`NFVIEW_UI_SCRIPT` 的按鍵在 log 只寫 `key (PIN box)`。

#### 假目錄的設定檔

`--fake tests/fixtures/browse` 的 Netflix 假目錄有 4 個設定檔。設定檔定義在 `profiles.json`，由 `gen-profiles.py` 產生：

| 順序 | 名稱 | 說明 |
|---|---|---|
| #1 | 小明 | 假工作階段一開始的設定檔。首頁是 `home.json`。 |
| #2 | 家庭 | 首頁是 `home-profile-family.json`。 |
| #3 | 兒童 | 兒童設定檔。首頁是 `home-profile-kids.json`。 |
| #4 | 上鎖 | 有 PIN。PIN 在 `profiles.json`。首頁是 `home-profile-locked.json`。 |

- #2～#4 的首頁只有自己的測試片名。搜尋也只找到自己首頁的片名。
- 目錄沒有 `profiles.json` 時，Netflix 假目錄沒有設定檔，不顯示選單。
- `--fake` 把選擇的設定檔寫在 `$XDG_CONFIG_HOME/omniplay/fake/services.json`，不改真實的 `services.json`（4.2 節）。測試時仍然設暫時的 `XDG_CONFIG_HOME`：

```
XDG_CONFIG_HOME=$(mktemp -d) tools/headless.sh ./target/release/omniplay browse --fake tests/fixtures/browse
```

- 舊的 `browse --fake` 測試腳本開始時會先遇到設定檔選單。在腳本開頭加 `key=enter`，選擇 #1。#1 的首頁和之前相同。

### 4.10 登入失效與重新登入

#### 目錄快取

- 每次成功讀取 1 個服務的首頁後，程式覆寫這個服務、這個設定檔的目錄快取。
- 寫入後，log 有 `[catalog_cache] service=<服務> page=<頁面> wrote titles=<片數>`。首頁的 `<頁面>` 是 `home`。頂端列的頁面用 4.12 節的 log 名稱，例如 `shows`。
- 位置是 `~/.cache/omniplay/catalog/<服務>/<雜湊>/home.json`。`<雜湊>` 由設定檔 id 算出，路徑中沒有設定檔 id。
- 檔案權限是 `0600`，目錄權限是 `0700`。
- 快取只有 5 種欄位：`title`（片名）、`id`、`rank`（排名）、`poster`（海報網址，不含查詢參數）、`fetched`（取得時間，Unix 秒數）。
- 快取沒有 cookie、token、`authURL` 或金鑰。
- 快取寫到目前使用的設定檔的目錄。`services.json` 記住的設定檔和目前的設定檔不同時，照目前的設定檔寫。
- 程式在取首頁前記下設定檔。取首頁期間切換了設定檔時，這次不寫快取。log 有 `service=<服務> cache skipped: profile changed`。下一次取首頁時照常寫入。
- Netflix 切換設定檔後，程式重新讀取工作階段資料。讀取失敗時，程式不寫 Netflix 的快取，直到下一次讀取成功。下一次切換成功時，讀取也成功。
- Disney+ 設定檔 id 有 2 個來源：設定檔清單中的 `activeProfile`，或最後 1 次成功切換的設定檔。程式還沒取得設定檔清單時，或切換失敗後，不寫 Disney+ 的快取。log 有 `service=disney cache skipped: no profile id`。
- `--fake` 的 Netflix 假目錄用假工作階段目前的設定檔 id 寫快取（見 4.9 節）。切換設定檔後，下一次的快取寫到新設定檔的目錄。上一個設定檔的快取不變。
- `--fake` 的 Disney+ 假目錄沒有設定檔，用設定檔 id `fake` 寫快取。
- `--fake` 的快取寫在 `~/.cache/omniplay/fake/catalog/`，不寫真實的目錄快取（4.2 節）。

#### 登入失效的分區

1 個服務的登入失效時，這個服務的分區改變如下。其他服務的分區不變。

- 快取在 7 天內：分區列出快取的片子。標題旁顯示 `登入已失效　目錄取得時間 <年-月-日 時:分>`。
- 快取超過 7 天或不存在：分區只顯示 `請重新登入 <服務>` 與「重新登入（L）」按鈕。
- 程式只讀 `services.json` 記住的設定檔的快取。沒有記住的設定檔時，當成沒有快取。程式不讀其他設定檔的快取。

#### 重新登入畫面

點選登入失效服務的片子、按「重新登入」或按 `L` 時，畫面顯示重新登入畫面。畫面上有：

- 登入提示，例如 `請重新登入 Disney+`。
- 要在終端機執行的指令：Netflix 是 `omniplay login netflix`，Disney+ 是 `omniplay login disney`。
- 「重新檢查（Enter）」與「取消（Esc）」按鈕。

畫面沒有文字輸入欄位。帳號與密碼只在終端機輸入。

重新登入的步驟：

1. 在終端機執行畫面上的指令，照提示登入。
2. 回到選片畫面。程式每 2 秒檢查 1 次登入資料檔的修改時間。修改時間改變時，程式自動重新檢查。
3. 也可以按 Enter 或「重新檢查」，立刻檢查。
4. 登入成功時，畫面回到選片畫面，`登入已失效` 消失。如果你是點選片子開啟這個畫面，程式開啟這部片的詳細頁並開始播放。
5. 登入仍然失效時，畫面顯示 `還沒有登入。請在終端機執行上面的指令，再按「重新檢查」。`。

按 `Esc` 或「取消」，回到選片畫面。

按 `Q` 結束程式，和選片畫面的其他地方相同。畫面沒有文字輸入欄位，所以 `Q` 一定是結束程式。程式停止檢查登入資料檔，照一般結束的順序收尾。log 是 `[browse] t=<秒> quit via=Q relogin=<服務>`。

程式只讀取登入資料檔的修改時間，不讀內容。背景執行緒做這個檢查，畫面不會停住。

log：

- 開啟畫面：`relogin open service=<服務> id=<id>`。
- 每次檢查：`relogin check service=<服務> via=<enter|button|mtime>`，接著 `service=<服務> login reload`。
- 結果：`relogin ok service=<服務>` 或 `relogin failed service=<服務> still_expired=<true|false>`。

#### 測試用的注入

用環境變數 `NFVIEW_FAKE_AUTH_EXPIRED` 讓程式把服務當成登入失效：

```
NFVIEW_FAKE_AUTH_EXPIRED=disney tools/headless.sh ./target/release/omniplay browse --fake tests/fixtures/browse
```

- 格式是 `<服務 id>[,<服務 id>]`。服務 id 是 `netflix` 或 `disney`。
- 程式只改變對登入狀態的判斷，不改登入資料檔。
- 不認得的服務 id：程式印 1 行警告，不使用這個 id。
- `--fake` 與登入的帳號都有作用。
- 登入資料檔的修改時間改變後，下一次檢查時注入解除。用 `touch` 改修改時間，可以測試自動檢查與重新登入成功。
- `--fake` 看的登入資料檔在 `$XDG_CONFIG_HOME/omniplay/fake/` 下面：`netflix/cookies.json` 與 `disney/login.json`。`touch` 這 2 個檔。

測試時，把 `XDG_CONFIG_HOME` 與 `XDG_CACHE_HOME` 設成新的暫存目錄，不要用真實的目錄。要顯示 `--fake` 的快取，`fake/services.json` 要記住設定檔：Netflix 是 #1 的 id `FAKEPRF-A1`，Disney+ 是 `fake`。Netflix 記住設定檔時，程式也不顯示第一次的設定檔選單：

```
export XDG_CONFIG_HOME=$(mktemp -d) XDG_CACHE_HOME=$(mktemp -d)
mkdir -p $XDG_CONFIG_HOME/omniplay/fake/disney
echo '{"test":true}' > $XDG_CONFIG_HOME/omniplay/fake/disney/login.json
echo '{"netflix":{"profile":"FAKEPRF-A1"},"disney":{"profile":"fake"}}' > $XDG_CONFIG_HOME/omniplay/fake/services.json
```

### 4.11 移除與加回服務

在瀏覽視窗可以移除 1 個服務。移除的服務不顯示分區，搜尋也不找這個服務。之後可以再加回。

#### 移除服務

1. 在首頁按 `Delete`。也可以點分區標題旁的「移除這個服務（Del）」。
2. 畫面顯示確認畫面，例如「移除「Disney+」？」與「登入資料保留，加回時不用重新登入。」。
3. 按 `Delete` 時，確認畫面的服務是焦點所在分區的服務。要換服務時，按上方向鍵或下方向鍵。
4. 按 `Enter` 或「移除（Enter）」移除。按 `Esc` 或「取消（Esc）」取消。

移除後：

- 這個服務的分區消失。其他分區不變。
- 這個服務的請求停止。已送出的請求回來時，程式丟棄結果，不顯示。
- 程式在服務設定檔 `services.json` 把這個服務的 `enabled` 改成 `false`。其他欄位不變，例如 `profile`。
- 程式不刪除登入資料檔，也不讀取或改寫它。
- 下次開啟 `omniplay browse` 時，這個服務仍然是移除的狀態。
- 這個服務的重新登入畫面開啟時，畫面關閉。程式停止檢查登入資料檔的修改時間。

#### 加回服務

1. 在首頁按 `A`。也可以點頂端列的「加入服務（A）」。這個按鈕只在有移除的服務時顯示。
2. 畫面列出移除的服務。用上方向鍵、下方向鍵選擇服務。
3. 按 `Enter` 加回。也可以用滑鼠點選服務。按 `Esc` 關閉畫面。

加回後：

- 程式把 `enabled` 改成 `true`，再載入這個服務的分區。
- 設定檔照 4.9 節的規則：有記住的設定檔時直接使用，沒有時顯示設定檔選單。
- 登入資料仍然有效時，分區直接出現，不顯示重新登入畫面。
- 登入已失效時，分區照 4.10 節顯示，並開啟重新登入畫面。步驟見 4.10 節。按 `Esc` 關閉畫面後，分區保留。

#### 所有服務都移除時

首頁顯示「沒有加入的服務。」與「加入服務（A）」按鈕。這不是錯誤。按 `A`、`Enter` 或這個按鈕，開啟加入服務的畫面。

#### 服務設定檔

- 檔案不存在，或服務沒有 `enabled` 欄位時，這個服務算加入。只有 `"enabled": false` 算移除。
- 檔案的權限是 `0600`。檔案只有 `enabled` 與設定檔 id，沒有登入資料。
- 檔案不是正確的 JSON 時，程式不改寫檔案。畫面顯示「無法寫入服務設定檔，服務沒有改變。」。
- log 只寫 `service=<服務 id> removed` 與 `service=<服務 id> added`，不寫檔案內容。
- 測試時設暫時的 `XDG_CONFIG_HOME`，不要改到真實的 `services.json`。`--fake` 改寫的是 `$XDG_CONFIG_HOME/omniplay/fake/services.json`（4.2 節）。

### 4.12 頂端列、主打區、排的箭頭與排名

#### 頂端列

每一頁的頂端都有頂端列。往下捲動時，頂端列不移動。頂端列有下面 4 項，與「頂端列的頁面」中服務有提供的頁面：

| 項目 | 動作 |
|---|---|
| 首頁 | 回到首頁，捲到最上面，焦點移到第 1 排。 |
| 我的清單 | 開啟我的清單的頁面（見「頂端列的頁面」）。沒有服務有這一頁時，文字是灰色。點選時，畫面底部顯示「我的清單：之後的版本提供」。 |
| 搜尋 / | 回到首頁，再開啟搜尋頁。和 `/` 相同。已經開啟搜尋頁時，回到搜尋頁，保留輸入的文字與結果。 |
| 設定檔 P | 回到首頁，再開啟設定檔切換選單。和 `P` 相同：選單的服務依點選前的焦點決定。沒有服務支援設定檔時，文字是灰色，點選沒有動作。 |

- 在詳細頁與搜尋頁，頂端列左邊另有「返回」按鈕。
- 外觀（UX-STYLE-HOME，REQ-STY-002）：頂端列高 80。左右邊界依視窗寬度是 36、48 或 60 點。每個項目是高 44、圓角 24 的膠囊形，字級 16，項目之間的間距 6。搜尋與設定檔靠右。
  - 目前的頁面：白字，底是 20% 的白色。其他項目：70% 的白字，沒有底。
  - 頁面在最上面時，頂端列的底是由上往下變淡的黑色漸層。頁面往下捲動後，底換成黑色。
  - 鍵盤焦點所在的項目外面有 1 圈白框，粗 2。
- 用鍵盤選擇：在首頁的第 1 排按上方向鍵。有主打區時，焦點先到主打區，再按 1 次上方向鍵到頂端列。用左、右方向鍵選項目，按 `Enter` 執行。按下方向鍵回到主打區或第 1 排。
- log 記錄 `nav=<項目> via=<方式>`。`<方式>` 是 `click`、`enter`、`menu-click` 或 `menu-enter`。`<項目>` 是 `home`、`mylist`、`search`、`profile`、`browse`，或下面的頁面名稱。
- 在首頁或頂端列的頁面上按 `Esc`，留在這一頁，log 記錄 `page=<頁面> esc stay`。在詳細頁與搜尋頁按 `Esc`，回到上一頁。

#### 瀏覽選單

視窗寬度放不下全部項目時，頂端列顯示「瀏覽」選單。

- 放不下的項目從按照語言瀏覽往左，依序收進選單。搜尋與設定檔一定留在頂端列。
- 「瀏覽」顯示在收進去的項目原本的位置。目前的頁面在選單中時，「瀏覽」顯示為選取狀態。
- 點「瀏覽」開啟選單，再點 1 次關閉。點選單中的項目，開啟對應的頁面。點選單以外的地方，選單關閉。
- 鍵盤：焦點移到「瀏覽」，按 `Enter` 開啟選單。用上、下方向鍵選項目，按 `Enter` 開啟。按 `Esc` 關閉選單，頁面不變。
- 視窗放寬到全部放得下時，選單關閉，「瀏覽」不顯示。
- 選單開著時，方向鍵、`Enter`、`Esc` 以外的按鍵先關閉選單，再執行原本的動作。例如按 `/`，選單關閉，再開啟搜尋頁。開啟搜尋頁、設定檔選單、移除或加入服務的畫面時，選單也關閉。在搜尋頁的輸入框打字時，選單也關閉。
- 視窗寬度的下限是 468 點：「瀏覽」、搜尋、設定檔，加上左右邊界，與「返回」、「加入服務」中較寬的一個。視窗不能縮到比下限窄。
- 頂端列的分配改變時，log 記錄 `bar room=<點數> shown=<頂端列的項目> menu=<選單的項目>`。開啟選單時記錄 `menu=browse open items=<項目>`，關閉時記錄 `menu=browse close via=<原因>`。
- 測試時，用 `NFVIEW_UI_SCRIPT` 的 `size=<寬>,<高>` 改變視窗大小。例如 `2:size=700,720`。寬度小於下限時，程式改用下限，stderr 印 `script: size width <寬> below the least width, 468`。

#### 頂端列的頁面

頂端列另有 5 個頁面。頂端列共 8 項，順序是：首頁、節目、電影、最新熱門、我的清單、按照語言瀏覽、搜尋、設定檔。沒有「我的頁面」與「遊戲」。

| 項目 | log 的名稱 |
|---|---|
| 節目 | `shows` |
| 電影 | `movies` |
| 最新熱門 | `new` |
| 我的清單 | `my` |
| 按照語言瀏覽 | `languages` |

- 至少 1 個服務有這一頁時，頂端列才顯示這一項。沒有服務有這一頁時，這一項不顯示。
- 頁面的每個分區是 1 個服務。服務沒有這一頁時，頁面沒有這個服務的分區。
- 頁面的排、卡片、按鍵、滑鼠、捲動與詳細頁，都和首頁相同。頁面沒有主打區。
- 第 1 次開啟頁面時，程式讀取這一頁的資料。之後再開啟，程式顯示上次的內容，不再讀取。
- 切換設定檔、移除或加回服務時，程式回到首頁，丟掉所有頁面的內容。下次開啟頁面時，程式重新讀取。
- 服務的設定檔還沒設定好時（啟動時或加回服務後），頁面沒有這個服務的分區。所有服務都沒有設定好時，頂端列不顯示頁面。設定好時，程式回到首頁，丟掉所有頁面的內容。
- Netflix 的帳號還沒有頁面。`--fake` 的假目錄有 5 頁。
- Disney+ 的帳號有 3 頁：
  - 節目：Disney+ 的影集頁。
  - 電影：Disney+ 的電影頁。
  - 我的清單：只有 Disney+ 的片單。排照服務給的顯示，不合併成 1 排。片單是空的時，分區顯示「片單中沒有內容」，不是錯誤。
  - 頁面沒有主打區，也沒有品牌排。
  - 開啟 1 頁送 2 個請求。捲動排的方式和首頁相同。
  - 每頁的目錄快取分開寫在設定檔的快取目錄下：`page-shows/`、`page-movies/`、`page-my/`。寫入規則和首頁相同。切換設定檔時取得的頁面不寫快取。
- 頁面在首頁的位置顯示。按「首頁」回到首頁。在頁面上開啟的詳細頁與搜尋頁，按 `Esc` 回到這個頁面。
- log：
  - 第 1 次開啟：`page=<頁面> open services=<服務>`，每個服務讀完後 `page=<頁面> ready ms=<毫秒> service=<服務> rows=<排數>`。
  - 再次開啟：`page=<頁面> shown rows=<排數>`。回到首頁：`page=home shown`。
  - 讀取失敗：`error page=<頁面> service=<服務> retry (<錯誤>)`。按 `F5` 重新讀取失敗的服務。

假目錄的頁面：

- Netflix 假目錄的檔案是 `page-<log 的名稱>.json`，例如 `page-shows.json`。Disney+ 假目錄的檔案是 `disney-page-<log 的名稱>.json`。格式和 `home.json` 相同。
- `tests/fixtures/browse` 有 Netflix 的 5 頁，與 Disney+ 的節目、電影、我的清單 3 頁。檔案由 `gen-pages.py` 產生。
- 測試某一頁不顯示：把整個目錄複製到暫存目錄，刪除這一頁的檔案，再用 `--fake <暫存目錄>` 執行。

#### 主打區

服務的首頁資料有主打片時，首頁最上面顯示主打區。主打區有背景圖、片名、簡介、「播放」與「更多資訊」。

- 「更多資訊」開啟這部片的詳細頁。
- 「播放」開啟詳細頁，詳細頁的資料載入後開始播放。影集播放詳細頁播放鍵寫的那一集（4.13 節）。播放流程和詳細頁的播放相同。結束播放後，視窗回到詳細頁。
- 主打區不播放預告片，不使用片名標誌圖。
- 往下捲動時，主打區捲出畫面。回到第 1 排時，主打區再出現。
- 有 2 個以上服務有主打片時，只顯示分區順序第 1 個服務的主打片。
- 服務沒有主打片時，首頁從第 1 個分區開始，和沒有主打區的版本相同。
- 鍵盤：焦點在主打區時，左、右方向鍵選「播放」或「更多資訊」，`Enter` 執行。
- log：首頁載入時記錄 `billboard service=<服務> id=<id>`，沒有主打片時記錄 `billboard service=<服務> none`。按鈕記錄 `billboard play id=<id>` 或 `billboard info id=<id>`。

Netflix 的主打片是首頁資料中第 1 個 billboard 排的第 1 部片。主打片的簡介與背景圖在同一個首頁請求中取得，不另外送請求。Disney+ 目前沒有主打區。

#### 排的箭頭

滑鼠移到排上時，排的左右兩端出現箭頭。

- 點右箭頭 1 次，排往右捲動 1 頁。1 頁是畫面上完整顯示的海報數。
- 點左箭頭 1 次，排往左捲動 1 頁。
- 已經在排的開頭時，左箭頭是灰色，點選沒有動作。已載入的片名沒有下 1 頁，而且服務沒有下一批時，右箭頭也是灰色。
- 捲動後，這一排的焦點移到第 1 張看得到的海報。
- 方向鍵與橫向滾輪的動作不變。直向滾輪捲動整頁，見下方「滑鼠滾輪」。
- log 記錄 `row=<排> arrow=right left=<第 1 張看得到的海報的位置>`。位置從 0 開始。

#### 排的下一批提前載入

排的資料分批取得。首頁給每排前 20 張，之後每批 45 張。排往右移動後，播放器提前送下一批的請求，捲到排尾時通常已經到了（UX-ROW-PREFETCH，REQ-BRW-013）。

- 送出的時機：排往右移動後，右邊還沒顯示的已載入卡片少於 2 個畫面，而且服務還有下一批。
- 適用所有橫向移動：方向鍵、排的箭頭、橫向滾輪、拖曳與慣性。平滑捲動與慣性用目標位置判斷，不等動畫結束。
- 只往下或往上捲動整頁、只上下移動焦點時，不送請求。排已經往右移過（第 1 張看得到的卡片不是第 1 張）時，焦點移到這排也會判斷。
- 同一排同時最多 1 個請求。所有排合計同時最多 2 個請求。其他請求排隊，照送出的順序。
- 下一批到達時，接在排的右邊。看得到的卡片、焦點、捲動位置與動畫都不變。
- 下一批到達前捲到已載入的最後 1 張時，排停在最後 1 張。排尾不顯示「載入中…」，右箭頭照常顯示。下一批到達後，下 1 次操作照常往右。
- 請求失敗時，這排停止提前載入，排尾顯示「載入失敗，按 → 重試」。焦點在排尾時按右方向鍵重試。
- log：
  - 送出時：`row=<排> request from=<起點> ahead=<右邊還沒顯示的張數>`。要排隊時，行尾加 `queued`。排隊依所有分頁合計執行中的請求判斷。
  - 換頁、切設定檔、開始播放時，程式清掉不再需要的等待中請求，印 `loader drop stale rows=<數目>`。已經在執行的請求照常執行。清掉請求的排回到畫面後，往右移動時再送請求。
  - 到達時：`row=<排> loaded from=<起點> count=<張數> ms=<送出到到達的毫秒> total=<已載入張數> next=<下一批的起點，沒有時是 -> left=<第 1 張看得到的位置> col=<焦點>`。
  - 下一批到達前捲到最後 1 張時，印 1 次 `row=<排> end wait`。
- 假資料的最後 1 排「長排測試」有 180 張（`tests/fixtures/browse/gen-long-row.py`），用來測試提前載入。

#### 滑鼠滾輪

直向滾輪捲動整頁。首頁與頂端列的頁面用同一個規則。

- 捲動的距離和滾輪的量成正比。觸控板與平滑捲動依點數捲動。一般滾輪每格捲動 40 點（egui 預設的行高）。
- 滑鼠在排上或在排外，結果相同。排不左右移動。
- 滾輪不移動焦點。焦點所在的排完全捲出畫面時，焦點移到畫面內的排：
  - 往下捲：移到第 1 個完整看得到的排。
  - 往上捲：移到最後 1 個完整看得到的排。
  - 焦點留在排內的同一個位置。新的排卡片較少時，焦點移到最後 1 張。
  - 這時頁面不捲動，卡片不展開。
- 焦點在主打區，而且主打區完全捲出畫面時，焦點照上面的規則移到排上。焦點在頂端列時，焦點不動。
- 之後按方向鍵，焦點從新的位置移動。移動後焦點的排不在畫面內時，頁面才捲動。
- 橫向滾輪、`Shift` 加直向滾輪：在排內左右移動焦點，和之前相同。觸控板的雙指捲動見「撥動捲動」。
- 詳細頁開著時，直向滾輪移動選集的焦點，和之前相同。
- log：每次捲動記錄 `wheel dy=<點數> scroll=<頁面位置> top=<第 1 個看得到的排> focus row=<排> col=<位置> left=<排內第 1 張看得到的位置>`。`dy` 往下為正。`scroll` 是頁面頂端往下捲動的點數。焦點因捲動移動時，另外記錄 `focus row=<排> col=<位置> via=wheel`（拖曳時是 `via=drag`）。
- `NFVIEW_UI_SCRIPT` 的 `wheel=<n>`：送 n 格直向滾輪，負數往下。每格是 1 個畫面的 1 個事件。
- `NFVIEW_UI_SCRIPT` 的 `hwheel=<n>`：送 n 格橫向滾輪，負數往右。每格是 1 個畫面的 1 個事件。

#### 平滑捲動

捲動用動畫移到目標，不一次跳到目標（UX-SMOOTH-SCROLL，REQ-UX-068）。目標與焦點規則不變。

- 範圍：整頁的直向捲動、排的橫向捲動、詳細頁的集數清單、播放畫面的音軌與字幕清單。
- 時間：滾輪、方向鍵、詳細頁與清單 0.2 秒。排的箭頭（1 頁）0.4 秒。先快後慢，停在目標，不超過目標。
- 動畫中又捲動時，從目前的位置往新的目標移動。目標累加，畫面不跳回。
- 只有滾輪、按鍵與排的箭頭有動畫。資料載入、視窗大小改變、換頁、開清單時，直接跳到目標。
- 沒有動畫時，程式不重畫，閒置的 CPU 不增加。
- 設 `NFVIEW_UI_LAYOUT=1` 時，動畫的每 1 格，log 印 1 行 `[ui] scroll <名稱> pos=<位置> target=<目標> ms=<毫秒>`。名稱是 `page`、`row=<排>`、`details`、`menu=<audio 或 subs>`。位置的單位是點。`ms` 從開始移動算起，動畫中換目標時繼續累加。最後 1 行的 `pos` 等於 `target`。
- 設計見 `docs/design/UX-SMOOTH-SCROLL.md`。

#### 撥動捲動

按住拖曳捲動。放開後依速度繼續滑一段，再慢慢停下（UX-FLICK-SCROLL，REQ-UX-069）。

- 輸入：滑鼠左鍵按住拖曳、觸控螢幕的手指拖曳、觸控板的雙指捲動。全螢幕與視窗模式相同。
- 範圍：首頁與頂端列頁面的整頁直向。按在排的卡片上橫向拖曳時，捲動這一排。按在排外的橫向拖曳不捲動。詳細頁的集數清單可以直向拖曳。搜尋頁與播放畫面不撥動。
- 拖曳與點選：按下後移動不超過 6 個邏輯像素就放開，算點選。超過算拖曳，放開時不開卡片、不按按鈕。拖曳中卡片不展開。
- 方向：超過門檻時，移動量較大的方向決定這次拖曳的方向。
- 慣性：放開前 100 ms 的平均速度低於每秒 200 個邏輯像素時，不滑動。超過時，速度逐漸變小，1.5 秒內停下。到頁面或排的兩端時停下，不超出。
- 停下的位置：整頁停在任意位置。排與集數清單停下後，用 0.2 秒的動畫對齊最近的卡片或集。
- 滑動中按下、捲動滾輪或按鍵，慣性立刻停止。滑動中按下不移動就放開，只停止滑動，不算點選。
- 觸控板：手指在觸控板上時，畫面照捲動量移動。手指離開時開始慣性。觸控板沒有送出結束事件時，最後 1 次移動後 100 ms 當成手指離開。滑鼠滾輪沒有慣性，照上面的滾輪規則。
- 沒有捲動時，程式不重畫，閒置的 CPU 不增加。
- 設 `NFVIEW_UI_LAYOUT=1` 時，log 印 `[ui] drag <page、row=<排>、details 或 none> t=<秒>`、`[ui] fling v=<每秒邏輯像素> src=<drag、ended 或 timeout> t=<秒> last=<最後 1 次移動的秒>`、觸控板每次移動的 `[ui] pan dx=<點> dy=<點> t=<秒>`。慣性的每 1 格照平滑捲動印 `[ui] scroll` 行。
- 一律印的 log：`drag end <對象> pos=<點> v=<每秒邏輯像素> src=<來源>`、`fling stop`、`row=<排> drag left=<欄> col=<焦點>`、`details drag top=<列> focus=<集>`。焦點因拖曳移到畫面內的排時，印 `focus row=<排> col=<位置> via=drag`。
- `NFVIEW_UI_SCRIPT` 的測試動作（座標是邏輯像素）：
  - `press=<x>,<y>`、`move=<x>,<y>`、`release=<x>,<y>`：按下、移動、放開滑鼠左鍵。
  - `drag=<x>,<y>,<dx>,<dy>,<毫秒>[,<停住毫秒>]`：在 `x,y` 按下，用指定的時間移動 `dx,dy`，停住，再放開。例如 `3:drag=640,640,0,-300,100,0`。
  - `pan=start`、`pan=end`、`pan=cancel`、`pan=<dx>,<dy>`：觸控板的捲動事件，單位是點。`dy` 負數，頁面往下。
  - `swipe=<dx>,<dy>,<次數>,<間隔毫秒>[,noend]`：觸控板的開始、移動、結束。加 `noend` 不送結束。先用 `hover=` 把滑鼠移到要捲動的位置。
  - `fullscreen=on`、`fullscreen=off`：選片視窗切到全螢幕或切回。
- 設計見 `docs/design/UX-FLICK-SCROLL.md`。

#### 排名

服務標示為排行的排，前 10 張海報的左上角顯示排名數字 1～10。

- 數字的顏色與字型和其他介面文字相同。不使用服務的排行標誌。
- 海報用一般海報。
- Netflix 的排行排依首頁資料的排類型判斷（`topTen`）。這個規則還沒有用真實帳號確認。

#### 卡片

首頁與頂端列頁面的排用 16:9 的卡片。

- 卡片的大小依視窗寬度的 3 個區間決定（UX-STYLE-HOME，REQ-STY-003）：

| 視窗寬度 | 每排完整的卡片數 | 左邊界 | 排名稱字級 | 卡片圓角 |
|---|---|---|---|---|
| 1279 以下 | 4 | 36 | 18 | 8 |
| 1280～1599 | 5 | 48 | 24 | 12 |
| 1600 以上 | 6 | 60 | 24 | 12 |

- 卡片寬 =（視窗寬 − 2 × 左邊界 − 8 ×（卡片數 − 1）− 15）÷ 卡片數，高是寬的 9/16。卡片之間的間距 8。排的右端露出下一張卡片的一部分。
- 排名稱和卡片的間距 10。上一排的卡片和下一排的名稱之間的間距 32。
- 卡片有圖時，卡片上不印片名文字。圖上已有片名字樣。沒有圖時，卡片印文字片名。
- 有進度的電影，卡片圖的下方內側有 1 條進度條（REQ-STY-004）。進度條寬是卡片寬的 60%，左右置中，高 3。底是灰色，已看的部分是白色。
- 鍵盤焦點所在的卡片外面有 1 圈白框，粗 2，圓角和卡片相同。
- 影集只在「繼續觀看」排畫進度條。首頁資料沒有這部影集的進度時，程式另外讀取目前這一集。每頁 1 個請求。結果回來後補上進度條。
- 排的右上角不顯示 `#<排序> <已載入>/<總數>`。設 `NFVIEW_UI_LAYOUT=1` 時才顯示。

#### 展開卡片

滑鼠停在卡片上 0.4 秒，卡片開始展開。0.3 秒後完全展開。

- 展開的卡片寬度是原卡片的 1.5 倍，蓋在其他卡片上。展開框留在左右邊界之內，不超出頁面。第 1 張卡片的展開框從卡片的左邊開始。
- 展開框的高是圖的高加 159（視窗寬度 1279 以下）或 166。圓角 6，下方有陰影（REQ-STY-005）。
- 上半部是卡片的圖。下半部有 3 個按鈕：播放（34×34，白底）、我的清單、更多資訊（38×38，深色半透明的底）。按鈕之間的間距 8。按鈕下方是類型與長度，字級 16，淺灰色。服務不支援我的清單時，沒有我的清單按鈕。
- 播放：開啟詳細頁，載入後從詳細頁播放。和主打區的「播放」相同。
- 我的清單：片子不在清單中時，按鈕是「+」，按下加入。片子在清單中時，按鈕是勾，按下移除。滑鼠停在按鈕上時，顯示「加入我的清單」或「移除」。按下後卡片不收回。見 4.14 節。
- 鍵盤：卡片完全展開時，按 `Tab` 把焦點移到下一個按鈕，按 `Shift`＋`Tab` 移到上一個按鈕。焦點所在的按鈕外面有 1 圈白色的框，粗 2。按 `Enter` 執行這個按鈕。
- 更多資訊，或點卡片的其他位置：開啟詳細頁。
- 有進度的片子顯示進度條與「已看/總長」的分鐘數，例如「19 分鐘/59 分鐘」。影集另顯示季、集與集名，例如「第 2 季第 4 集：集名」。
- 影集的目前這一集，在卡片開始展開時讀取 1 次。結果保留到首頁重新載入。滑鼠只是經過卡片時，程式不讀取。讀取失敗時，卡片照常展開，不顯示進度與集名。
- 滑鼠離開展開的卡片時，卡片立刻收回。
- 鍵盤的焦點不展開卡片。
- log：`card open start row=<排> col=<位置> id=<id> wait_ms=<停留毫秒>`、`card open full ... ms=<停留到完全展開的毫秒>`、`card close ... via=<leave|page|click>`。影集的讀取記錄 `card current request service=<服務> why=<card|row> ids=<數量>`。log 不印片名。

#### 滑鼠游標

滑鼠移到可以點的元件上時，游標變成手形。例如卡片、排的箭頭、展開卡片的按鈕、頂端列、詳細頁的按鈕與集、設定檔按鈕。移到空白處或文字上時，游標恢復成一般游標。播放畫面照舊。

設 `NFVIEW_UI_LAYOUT=1` 時，游標改變的那 1 格，log 印 1 行 `[ui] cursor <pointer 或 default>`。

#### 測試用的版面紀錄

設 `NFVIEW_UI_LAYOUT=1` 時，瀏覽畫面另外印下面的 log 行。內容改變時才印。

- `[ui] layout home tile=<寬>x<高> ratio=<寬高比> cols=<完整的卡片數> peek=<露出的比例> x0=<第 1 張的 x> step=<卡片間距> rows=<排>@<卡片頂端的 y>,… band=<區間> radius=<卡片圓角> gap=<卡片間距> row_gap=<排的間距> title_gap=<排名稱和卡片的間距> title_font=<排名稱字級> titles=<排>@<x>,<y>,<高>,…`。`rows` 與 `titles` 只列畫面中的排。
- `[ui] layout bar rect=<矩形> pad=<左右邊界> bg=<顏色> font=<字級> radius=<圓角> gap=<間距> text=<顏色> sel_text=<顏色> sel_bg=<顏色> focus=<焦點項目的矩形> ring=<粗>:<顏色> items=<名稱>@<矩形>:<文字寬>[:sel],…`：頂端列。`bg` 是捲動後的 `000000ff`，或捲動前的漸層 `shade:000000cc`。
- `[ui] layout progress track=<顏色> watched=<顏色> bars=<排>:<位置>@<矩形>:<已看的寬>:<比例>,…`：完整在視窗內的卡片的進度條。
- `[ui] layout focus tile=<矩形> ring=<粗>:<顏色> radius=<圓角>`：焦點所在的卡片。焦點不在卡片上時是 `-`。
- 矩形是 `x,y,寬,高`。顏色是 `rrggbbaa`，不預乘透明度。
- `[ui] layout card row=<排> col=<位置> card=<x>,<y>,<寬>,<高> play=<矩形> mylist=<矩形> info=<矩形> radius=<圓角> shadow=<顏色>:<x>,<y>:<模糊> bg=<顏色> btn_bg=<顏色> play_bg=<顏色> text=<顏色> font=<字級> focus=<按鈕>:<焦點框的外框>`：完全展開的卡片與按鈕。`NFVIEW_UI_SCRIPT` 的 `hover=` 與 `tap=` 用這些座標。服務不支援我的清單時，沒有 `mylist=`。
- `[ui] mylist card id=<id> button=<add|remove|busy|none> focus=<play|mylist|info|->`：展開卡片的我的清單按鈕。`none`：沒有按鈕。
- `[ui] mylist details id=<id> button=<add|remove|busy> focus=<play|mylist> rect=<x>,<y>,<寬>,<高>`：詳細頁的我的清單按鈕。
- `[ui] layout profile <元素>`：設定檔畫面的背景、標題、各設定檔按鈕、焦點框與「關閉」。每種元素 1 行。欄位見 `docs/design/UX-STYLE-PROFILE.md` 第 5 節。

#### 假目錄的主打區與排行排

`tests/fixtures/browse/home-ux.json` 是 Netflix 假目錄的附加資料：

- `billboard`：主打片的 id。
- `rows`：加在 `home.json` 各排後面的排。repo 附的檔案有 1 個 10 部片的 `topTen` 排，與 1 個「卡片測試」排。「卡片測試」排的片子在 `titles-ux-card.json`（`gen-ux-card.py` 產生），有 1 部有進度的電影、1 部有目前這一集的影集與 1 部沒有進度的電影。`home.json` 的「繼續觀看」排最後 2 部是這個檔案的影集，首頁資料沒有它們的進度。

不要主打區與排行排時，複製假目錄，刪除複製目錄中的 `home-ux.json`：

```
d=$(mktemp -d)
cp -r tests/fixtures/browse/. "$d"
rm "$d/home-ux.json"
tools/headless.sh ./target/release/omniplay browse --fake "$d"
```

### 4.13 詳細頁

詳細頁開在原本頁面的上方。原本的頁面（首頁或搜尋頁）留在下層，加上深色遮罩。下層的頁面不接受操作。

- 開啟詳細頁：點卡片，或把焦點移到卡片再按 `Enter`。每一排都一樣，包含「繼續觀看」。點卡片不會直接播放。「繼續觀看」的片子在詳細頁按播放鍵，從上次的位置播放（見 4.1 節）。
- 關閉詳細頁：按 `Esc`、點「關閉 Esc」、點詳細頁外的深色區域，或點頂端列的「返回」。
- 關閉後，首頁的捲動位置與焦點和開啟前相同。從搜尋頁開啟時，回到搜尋頁，輸入的文字與結果不變。
- 結束播放後，視窗回到同一個詳細頁。電影播完時，從播完畫面按「返回瀏覽」後回到這裡。再按 `Esc`，回到首頁的原位置。
- log：關閉後回到首頁時，記錄 `page=home back top=<第 1 排看得到的排>` 與 `focus row=<排> col=<位置>`。

#### 播放鍵

播放鍵的文字依觀看進度決定：

| 片子 | 播放鍵 |
|---|---|
| 電影，沒有進度 | 播放 |
| 電影，有進度 | 繼續播放 |
| 電影，已看完 | 播放（從頭開始） |
| 影集 | `播放 第 X 季第 Y 集` 或 `繼續播放 第 X 季第 Y 集` |

- 「有進度」：照 4.1 節的規則，播放從 bookmark 開始。
- 影集要播的集：
  1. 服務有「目前這一集」的資料時，用這一集。
  2. 沒有時，用最後一個有進度的集。
  3. 這一集已看完時，改用下一集。本季的最後一集已看完時，用下一季的第 1 集。
  4. 沒有任何進度時，用第 1 季第 1 集。
- 要播的集在其他季時，詳細頁開啟後自動切換到那一季。
- 開啟詳細頁時，選集的焦點在要播的集。按 `Enter` 播放焦點所在的集。
- 沒有進度資料的服務（Disney+），播放鍵照「沒有進度」顯示。
- log：記錄 `play pick season=<季> episode=<集> id=<集的 id> resume=<true|false>`。
- Netflix 的「目前這一集」用目錄的 `current` 資料。這個規則還沒有用真實帳號確認。

#### 選集

- 每集顯示縮圖、集數、集名、長度與簡介。服務沒有簡介時，不顯示這一行。
- 有進度的集，縮圖底部有進度條。已看完的集，進度條是滿的。
- 有 2 季以上時，選集的右上方有季的下拉選單。只有 1 季時，沒有下拉選單。
- 下拉選單開啟時，按 `Esc` 只關閉下拉選單。
- 左方向鍵、右方向鍵也可以換季。
- 上方向鍵、下方向鍵移動選集的焦點。點 1 集，就播放這一集。

#### 我的清單按鈕

播放鍵的右邊有我的清單按鈕。服務不支援我的清單時，沒有這個按鈕。

- 片子不在清單中時，按鈕是「加入我的清單」。片子在清單中時，按鈕是「移除」。
- 按 `Tab`，焦點在播放鍵與我的清單按鈕之間切換。焦點所在的按鈕外面有 1 圈淺灰色的框。
- 焦點在我的清單按鈕時，按 `Enter` 加入或移除。焦點在播放鍵時，按 `Enter` 照舊播放。
- 規則見 4.14 節。

#### 假目錄的詳細頁測試片

`tests/fixtures/browse/titles-ux-details.json` 有下列測試片。在搜尋頁輸入 `詳細頁` 可以找到：

| id | 片子 | 播放鍵 |
|---|---|---|
| 89201 | 沒有進度的電影 | 播放 |
| 89202 | 有進度的電影 | 繼續播放 |
| 89203 | 2 季的影集，看到第 1 季第 3 集 | 繼續播放 第 1 季第 3 集 |
| 89204 | 1 季的影集，沒有進度 | 播放 第 1 季第 1 集 |
| 89205 | 2 季的影集，有「目前這一集」的資料 | 繼續播放 第 2 季第 2 集 |

### 4.14 我的清單

可以從詳細頁與展開卡片，把片子加入我的清單或從清單移除。

- 片子是否在清單中：看首頁的「我的清單」排有沒有這部片。不另外送請求。「我的清單」排只載入前 20 部片。排中還沒載入的片子，按鈕顯示「加入我的清單」。
- 每按 1 次，送 1 個請求。送出後到收到回應前，按鈕不接受按下。
- 成功時：
  - 加入：片子排到首頁「我的清單」排的最前面。清單原本是空的時，首頁出現「我的清單」排。
  - 移除：片子從排中消失。清單變成空的時，這一排消失。之後再加入，這一排回到原來的位置。
  - 頂端列「我的清單」頁面已開啟過時，頁面中的排也同樣更新。
  - 更新不送請求，不重新讀取首頁。焦點留在原來的排與片子。
- 失敗時：按鈕不變，畫面底部顯示 1 行「我的清單沒有更新：<原因>」。
- 支援的服務：只有 Netflix 的假目錄（`--fake`）。Netflix 與 Disney+ 的真實目錄還不支援，所以沒有按鈕。Disney+ 的假目錄也不支援。
- 假目錄的清單只存在記憶體中。程式結束後恢復成檔案的內容。不寫任何檔案。
- 假目錄的「兒童」設定檔沒有「我的清單」排。用它測試清單原本是空的情況。
- 假目錄注入失敗：`config.json` 的 `fail` 加 `{"op": "list", "from_s": 0, "to_s": 600}`。
- log：
  - `list send id=<id> add=<true|false> via=<details|card>`：送出。
  - `list done id=<id> add=<true|false> in_list=<true|false> ms=<按下到回應的毫秒>`：成功。
  - `list row tab=<home|my> service=<服務> id=<id> op=<insert|remove|add|drop> row=<排> items=<排的總數>`：排的更新。`add` 是新增這一排，`drop` 是移除這一排。
  - `error list id=<id> add=<true|false> ms=<毫秒> (<原因>)`：失敗。
  - 假目錄每次請求印 `[fake] list id=<id> add=<true|false> items=<清單的數量>`。
  - log 不印片名。
- 已知限制：設定 `NFVIEW_INJECT_NET_DELAY` 或 `NFVIEW_FAKE_AUTH_EXPIRED` 時，沒有我的清單按鈕。

### 4.15 右鍵選單

在卡片、詳細頁的集與播放畫面的影片上按右鍵，開啟選單。選單的項目都是現有的功能，也有對應的按鈕或按鍵。版面見 `docs/design/UX-CONTEXT-MENU-BROWSE.md` 與 `docs/design/UX-CONTEXT-MENU-PLAYER.md`。

| 位置 | 項目 | 相同的入口 |
|---|---|---|
| 卡片（首頁、各頁的排、繼續觀看、展開的卡片、搜尋結果） | 播放 | 展開卡片的播放鍵 |
| | 詳細資料 | 點卡片、`Enter` |
| | 加入我的清單／從我的清單移除 | 展開卡片的我的清單按鈕。服務不支援我的清單時，沒有這一項 |
| 詳細頁的集 | 播放這一集 | 點這一集 |
| 播放畫面的影片（視窗與全螢幕） | 暫停／播放 | `Space`、`K`、控制列的播放鍵 |
| | 音軌與字幕 | `A`、控制列的按鈕 |
| | 全螢幕／離開全螢幕 | `F`、控制列的全螢幕鍵 |
| | 返回 | 返回按鈕。獨立的播放視窗（`play`、`test-play`）沒有返回按鈕，和 `Q` 相同，關閉視窗 |

- 其他位置按右鍵，不開選單，也不做其他事。播放畫面的控制列、返回按鈕、面板與其他按鈕都算其他位置。
- 播放畫面：音軌與字幕面板、速度選單、選集面板、下一集倒數、「還在看嗎」的提示開著時，不開選單。錯誤畫面與片尾畫面也不開。
- 播放畫面：選單開著時，播放照常進行，控制列與游標不隱藏。按鍵與滾輪交給選單，所以 `Space` 不暫停，`Esc` 只關閉選單。
- 播放畫面：右鍵不暫停，不算雙擊的 1 下，不拖動視窗或進度條，不改音量。
- 播放畫面用鍵盤開啟時，選單開在影片畫面的左上角。
- 鍵盤：焦點在卡片或集上時，按選單鍵或 `Shift`+`F10`。選單開在焦點元件的左上角，第 1 項有焦點。
- 操作：上鍵、下鍵移動焦點，`Enter` 或左鍵執行。`Esc`、點選單外面、視窗失去焦點時關閉。
- 點選單外面只關閉選單。點到的卡片或按鈕不動作。
- 選單開著時，按鍵、文字輸入與滾輪都不交給頁面。關閉後，焦點在開選單前的元件。
- 選單開著時，在選單上按住左鍵拖動，頁面與排不捲動，正在慣性捲動的排也不停。
- 選單的右邊或下面放不下時，往左或往上開。

測試：

- `NFVIEW_UI_SCRIPT` 的 `rtap=<x>,<y>`：把滑鼠移到這個位置，按 1 下右鍵。`browse` 與 `test-play` 都可以用。
- `key=menu`：選單鍵。`key=shift+f10`：`Shift`+`F10`。`key=` 的鍵名前面可以加 `shift+`、`ctrl+`、`alt+`。
- `window-focus=off`：送出「視窗失去焦點」。`window-focus=on`：送出「視窗取得焦點」。`browse` 與 `test-play` 都可以用。
- 設 `NFVIEW_UI_LAYOUT=1` 時，log 印：
  - `[ui] context open at=<card、episode 或 player> items=<項目代號,…>`。卡片與集的代號是 `play`、`details`、`mylist`。播放畫面的代號是 `pause`、`tracks`、`fullscreen`、`back`。
  - 播放畫面選項目的結果，用現有的行確認：`pause via=context`、`play via=context`、`menu panel open`、`fullscreen=<true|false> via=context`、`back via=context`、`quit via=context`。
  - `[ui] layout context menu=<x>,<y>,<寬>,<高> anchor=<x>,<y> window=<寬>,<高> via=<mouse 或 key>`。
  - `[ui] context pick=<項目代號>`。
  - `[ui] context close reason=<pick、esc、outside、focus 或 reopen>`。`reopen` 是在另 1 個位置按右鍵，開了新的選單。
  - log 不印片名與 id。

## 5. 字幕

播放開始時，程式選 `OMNIPLAY_SUB_LANG` 指定的字幕語言。如果沒有設定，程式選 `zh-Hant`（繁體中文）。

```
OMNIPLAY_SUB_LANG=en omniplay play 80000000
```

- `omniplay play` 與 `omniplay browse` 只讀 `OMNIPLAY_SUB_LANG`。這 2 個指令沒有 `--sub-lang` 參數。
- `--sub-lang <lang>` 只有 `omniplay test-play` 有。它的優先順序比 `OMNIPLAY_SUB_LANG` 高。
- `omniplay play --fake` 與 `omniplay browse --fake` 載入測試內容 Sintel 的字幕清單。Sintel 沒有 `zh-Hant`，所以預設不顯示字幕。要顯示時，設 `OMNIPLAY_SUB_LANG=en`。
- 播放中按 `C` 開啟或關閉字幕。按控制列的「音軌與字幕」按鈕或 `A`，在面板右欄選語言。見 6.1 節。
- 控制列顯示時，字幕整段往上移到控制列上方。控制列隱藏時，字幕回到原位。

### 5.1 字幕底框

字幕預設沒有底框。每行白字的右下方有 1 層黑色陰影。用 `--sub-bg-opacity <0-100>` 或環境變數 `OMNIPLAY_SUB_BG_OPACITY` 設定底框的不透明度。單位是百分比。

```
omniplay test-play --sub-bg-opacity 60
OMNIPLAY_SUB_BG_OPACITY=60 omniplay play 80000000
```

- `omniplay play`、`omniplay browse`、`omniplay test-play` 都有 `--sub-bg-opacity` 參數。
- 參數與環境變數都有設定時，程式用參數的值。
- 0 是全透明，程式不畫底框。100 是全黑。
- 不透明度小於 50 時，程式在每行文字加 1 層黑色陰影。這樣字在亮的畫面上也看得清楚。
- 值必須是 0～100 的整數。值不正確時，程式在 stderr 印 1 行警告，改用 0，繼續播放。
- `omniplay test-subs-render` 沒有這個參數，只讀 `OMNIPLAY_SUB_BG_OPACITY`。

### 5.2 台灣用語

字幕軌的語言是正體中文時，程式把大陸用語換成台灣用語，例如「點贊」換成「按讚」。預設開啟。

- 轉換的語言：`zh-Hant`、`zh-TW`、`zh-HK`、`zh-Hant-TW`、`zh-Hant-HK`。大小寫不分。
- 其他語言、`zh-Hans`、`zh-CN`、`zh` 不轉換。
- `--subs` 載入的檔案，語言是檔名去掉副檔名。例如 `zh-TW.vtt` 轉換，`subs.vtt` 不轉換。
- 程式只換用詞。標籤、時間、位置與樣式不變。
- 字典是 OpenCC 1.4.2 的台灣用語字典，在執行檔中。程式不下載字典，不送請求。
- 補充表與例外表在 `src/subs_twterms.tsv`。例外表的詞保持原樣，例如「項目」「文件」「登錄」「質量」。

設定方法有 4 種。程式用第 1 個有效的設定：

1. 參數 `--sub-twterms on` 或 `--sub-twterms off`。所有指令都有這個參數。
2. 環境變數 `OMNIPLAY_SUB_TWTERMS`。`1` 是開啟，`0` 是關閉。
3. 面板上記住的選擇。
4. 預設：開啟。

```
omniplay test-play --subs zh-TW.vtt --sub-lang zh-TW --sub-twterms off
OMNIPLAY_SUB_TWTERMS=0 omniplay play 80000000
```

- 值不正確時，程式在 stderr 印 1 行警告，改用下一個設定。
- 在面板切換「台灣用語」：
  1. 按 `A` 開啟音軌與字幕面板。
  2. 用下方向鍵移到字幕欄最下面的「台灣用語」。
  3. 按 `Enter` 或空白鍵。
- 切換後，畫面上的字幕立刻換成轉換後或原始的內容。播放不中斷。面板不關閉。
- 目前的字幕不是正體中文時，項目顯示「（停用）」。按 `Enter` 沒有動作。
- 程式把面板上的選擇存在 `~/.config/omniplay/settings.json`（`$XDG_CONFIG_HOME/omniplay/settings.json`）。權限是 `0600`。下次播放沿用這個選擇。`--fake` 與 `test-*` 指令改用 `$XDG_CONFIG_HOME/omniplay/fake/settings.json`（4.2 節）。
- 參數與環境變數的優先順序仍比記住的選擇高。
- log 印 `subs twterms on lang=<語言> changed=<改動的字數>` 或 `subs twterms off lang=<語言>`。log 不印字幕內容。

列出換掉的詞（預設關閉）：

- 參數 `--sub-twterms-log` 開啟。這個參數不帶值。所有指令都有這個參數。
- 沒有參數時，看環境變數 `OMNIPLAY_SUB_TWTERMS_LOG`。`1` 是開啟，`0` 是關閉。
- 2 種都沒有設定時是關閉。
- 環境變數是其他的值時，程式在 stderr 印 1 行警告，當成關閉。
- 這個選項不存進 `settings.json`。面板上沒有這個項目。

```
omniplay test-play --subs zh-TW.vtt --sub-lang zh-TW --sub-twterms-log
OMNIPLAY_SUB_TWTERMS_LOG=1 omniplay play 80000000
```

- 開啟時，`subs twterms on` 那行之後，每個詞對印 1 行 `subs twterms pair <原詞> -> <新詞> x<次數>`。
- 1 筆字典條目換掉的整個詞組是 1 個詞對。例如 `服務器 -> 伺服器`。程式不把詞組拆成單字。
- 由 2 筆字典條目組成的句子會列成 2 個詞對。例如「打開文件夾」列成 `打開 -> 開啟` 與 `文件夾 -> 資料夾`。
- 轉換分 2 段。第 2 段（異體字）的詞對，原詞是第 1 段轉換後的文字，不一定是字幕原文。
- 例外表的詞沒有換，不列出。
- 次數多的在前。次數相同時，照原詞的 Unicode 順序。
- 最多印 100 行。超過時，第 101 行印 `subs twterms pair ... <剩下的詞對數> more`。
- 沒有換掉任何詞、轉換關閉或語言不轉換時，不印詞對。
- 在面板把「台灣用語」切成開啟時，程式再印 1 次詞對。
- log 只印詞對與次數，不印整句字幕、時間碼、片名或 id。log 只寫到 stderr，不寫檔。

### 5.3 環境變數的舊名稱

給使用者的環境變數有 3 個：`OMNIPLAY_SUB_LANG`、`OMNIPLAY_SUB_BG_OPACITY`、`OMNIPLAY_NO_AUDIO`。舊名稱 `NFVIEW_SUB_LANG`、`NFVIEW_SUB_BG_OPACITY`、`NFVIEW_NO_AUDIO` 仍有效。

- 新舊名稱都有設定時，程式用新名稱的值。
- 值是空字串時，程式當作沒有設定。
- 第 9 節的開發用環境變數不改名，仍用 `NFVIEW_` 開頭。
- `OMNIPLAY_SUB_TWTERMS` 是 0.5.0 新增的變數（5.2 節），沒有舊名稱。
- `OMNIPLAY_SUB_TWTERMS_LOG` 是 0.6.0 新增的變數（5.2 節），沒有舊名稱。

## 6. 快捷鍵

### 6.1 播放畫面

控制列在畫面底部。按鈕都是圖示。滑鼠停在按鈕上時，出現按鈕的名稱與快捷鍵。

控制列有 2 列。上列是進度列，右邊是剩餘時間。下列是按鈕，由左到右的項目：

| 項目 | 動作 |
|---|---|
| 播放或暫停 | 播放或暫停。播完時是「重播」。 |
| 倒退 10 秒、快轉 10 秒 | 和左方向鍵、右方向鍵相同 |
| 音量 | 按喇叭圖示，靜音或取消靜音。右邊的滑桿調整音量。 |
| 片名 | 在中間。片名。影集另顯示季、集數與集名，例如「第 1 季第 3 集　集名」。`omniplay play` 沒有片名資料，不顯示。 |
| 下一集 | 影集才有。最後一集沒有。 |
| 選集 | 影集才有。 |
| 音軌與字幕 | 開啟或關閉面板。左欄是音軌，右欄是字幕。 |
| 播放速度 | 圖示是半圓的儀表加 1 根指針。開啟或關閉播放速度選單（3.3 節）。 |
| 全螢幕或視窗 | 切換全螢幕與視窗模式 |

- 沒有的功能不顯示按鈕。其他按鈕往右靠。
- 進度列：點一下跳到這個位置。拖動拖拉點，放開時跳轉。
- 控制列的大小依視窗內部寬度改變。寬度小於 1280 時用窄版，1280 以上用寬版。數值見 `docs/design/UX-STYLE-PLAYER.md`。

控制列的顯示規則：

- 滑鼠停止 3 秒，而且沒有按鍵時，控制列與游標隱藏。視窗模式與全螢幕相同。
- 移動滑鼠或按快捷鍵，控制列出現。
- 暫停時、播完時、面板或播放速度選單開啟時，控制列不隱藏。

在影片畫面上的滑鼠操作：

| 操作 | 動作 |
|---|---|
| 點一下 | 播放或暫停。等 0.18 秒，確認不是雙擊後才切換。 |
| 雙擊 | 全螢幕或視窗模式。第 2 下放開時切換。 |
| 按住左鍵拖動 | 移動整個視窗。滑鼠離開按下的位置超過 6 個像素後開始。只在視窗模式有效。 |

拖動的規則：

- 拖動不算點一下，也不算雙擊的其中 1 下。播放狀態不變。
- 在控制列、返回按鈕、面板上按下時，不拖動。這些項目照原本的方式操作。
- 面板開啟時，不拖動。在面板外按 1 下，關閉面板。
- 全螢幕時，不拖動。
- 視窗由視窗系統移動。log 印 1 行 `[ui] t=<秒> window drag start`。

| 按鍵 | 動作 |
|---|---|
| 空白鍵、`K` | 播放或暫停 |
| 左方向鍵、右方向鍵 | 往後或往前跳 10 秒 |
| 上方向鍵、下方向鍵 | 音量加或減 10% |
| `M` | 靜音或取消靜音 |
| `F` | 全螢幕或視窗模式 |
| `Esc` | 離開全螢幕；如果不是全螢幕，關閉面板 |
| `C` | 開啟或關閉字幕 |
| `A` | 開啟或關閉音軌與字幕面板。面板開啟時，焦點在字幕欄。 |
| `S` | 開啟或關閉播放速度選單。選單開啟時，目前的速度反白。 |
| `Q` | 結束播放器 |

播放器記住上次的音量與靜音狀態，下次播放沿用：

- 所有服務與本機播放共用 1 組值。
- 程式把值存在 `~/.config/omniplay/settings.json`（`$XDG_CONFIG_HOME/omniplay/settings.json`）。權限是 `0600`。欄位是 `volume`（0～100 的整數）與 `muted`（`true` 或 `false`）。檔案中的其他欄位不變。`--fake` 與 `test-*` 指令改用 `$XDG_CONFIG_HOME/omniplay/fake/settings.json`（4.2 節）。
- 靜音時，程式照樣存靜音前的音量。取消靜音時，音量回到這個值。
- 音量或靜音改變後，0.5 秒內沒有再改變時，程式存 1 次。結束播放時，有沒存的改變就再存 1 次。拖動滑桿時，程式不每格都存。
- 每次存檔，log 印 `[ui] volume saved=<音量> muted=<true 或 false>`。
- 播放開始時，log 印 `[ui] volume restored=<音量> muted=<true 或 false>`。
- 沒有存過、檔案損壞、值不是 0～100 的整數時，程式用預設值：音量 100%，不靜音。log 印 1 行 `[ui] warning: saved volume not used`。播放不中斷。

音軌與字幕面板開啟時，按鍵的動作不同：

| 按鍵 | 動作 |
|---|---|
| 上方向鍵、下方向鍵 | 在目前的欄中上移或下移 |
| 左方向鍵 | 移到音軌欄 |
| 右方向鍵 | 移到字幕欄 |
| 空白鍵、Enter | 選擇目前的項目，關閉面板。在「台灣用語」上按時，切換開關，面板不關閉（5.2 節）。 |
| `Esc` | 關閉面板。全螢幕時，`Esc` 離開全螢幕。 |

播放速度選單開啟時，按鍵的動作不同：

| 按鍵 | 動作 |
|---|---|
| 上方向鍵、下方向鍵 | 上移或下移 |
| 左方向鍵、右方向鍵 | 沒有動作 |
| 空白鍵、Enter | 選擇目前的速度，關閉選單 |
| `S` | 關閉選單 |
| `Esc` | 關閉選單。全螢幕時，`Esc` 離開全螢幕。 |

在 `omniplay browse` 的視窗中播放時，有 2 個按鍵不同：

| 按鍵 | 動作 |
|---|---|
| `Q` | 結束播放，回到詳細頁 |
| `Esc` | 不是全螢幕而且沒有開啟面板時，結束播放，回到詳細頁 |

播放畫面左上角有返回按鈕（往左的箭頭，滑鼠停留時出現「返回（Esc、Q）」），和控制列一起顯示與隱藏。按這個按鈕，播放器結束播放，回到詳細頁。全螢幕時，播放器先離開全螢幕。

在 `omniplay browse` 中播放影集時，另有下列按鍵（4.5 節）：

| 按鍵 | 動作 |
|---|---|
| `E` | 開啟或關閉選集面板 |
| `N` | 播放下一集。最後一集沒有動作。 |

選集面板開啟時，按鍵的動作不同：

| 按鍵 | 動作 |
|---|---|
| 上方向鍵、下方向鍵 | 在面板中上移或下移 |
| Enter | 播放目前的集。選到正在播放的集時，只關閉面板。 |
| `Esc`、`E` | 關閉面板 |

片尾的倒數顯示時：

| 按鍵 | 動作 |
|---|---|
| Enter | 立刻播放下一集 |
| `W` | 取消倒數，觀看片尾 |

「還在觀看嗎？」顯示時：

| 按鍵 | 動作 |
|---|---|
| 左方向鍵、上方向鍵 | 選「繼續播放」 |
| 右方向鍵、下方向鍵 | 選「返回」 |
| Enter、空白鍵 | 執行選到的按鈕 |
| `Esc` | 返回詳細頁 |

「跳過片頭」按鈕顯示時（4.5 節）：

| 按鍵 | 動作 |
|---|---|
| Enter | 跳到片頭結束的位置 |

電影的播完畫面（第 4 節開頭）：

| 按鍵 | 動作 |
|---|---|
| `Esc`、Enter | 釋放授權，回到開始播放前的畫面。和按「返回瀏覽」相同。 |
| `Q` | 釋放授權，結束程式 |

### 6.2 E123 畫面

播放名額已滿（E123）的畫面有 2 個按鈕。按鍵如下：

| 按鍵 | 動作 |
|---|---|
| Enter | 重試。見 7.1 節。 |
| `Esc` | 用 `omniplay play` 時，關閉視窗。在 `omniplay browse` 中，回到詳細頁。全螢幕時，`Esc` 先離開全螢幕。 |

重試後畫面顯示「準備播放…」。這時按 `Esc` 取消：

- 用 `omniplay play` 時，程式取消播放並關閉視窗。按 `Q` 的結果相同。
- 在 `omniplay browse` 中，程式取消播放，回到詳細頁。

### 6.3 瀏覽頁

| 按鍵 | 動作 |
|---|---|
| 方向鍵 | 移動焦點 |
| Enter | 開啟焦點所在的項目。在詳細頁播放電影，或播放焦點所在的集。在詳細頁，焦點在我的清單按鈕時，加入或移除。在展開的卡片，執行焦點所在的按鈕。 |
| `Tab` | 在詳細頁：焦點在播放鍵與我的清單按鈕之間切換。在完全展開的卡片：焦點移到下一個按鈕。見 4.14 節。 |
| `Shift`＋`Tab` | 在完全展開的卡片：焦點移到上一個按鈕 |
| `Esc` | 回到上一頁。在詳細頁：關閉詳細頁，回到下層的頁面。 |
| `/` | 在首頁開啟搜尋頁 |
| `P` | 在首頁開啟設定檔切換選單。見 4.9 節。 |
| `Delete` | 在首頁開啟移除服務的確認畫面。見 4.11 節。 |
| `A` | 在首頁開啟加入服務的畫面。有移除的服務時才有作用。見 4.11 節。 |
| `L` | 在首頁開啟登入失效服務的重新登入畫面（見 4.10 節） |
| 上方向鍵 | 在首頁的第 1 排：焦點移到主打區。在主打區：焦點移到頂端列。見 4.12 節。 |
| 下方向鍵 | 在頂端列：焦點移到主打區或第 1 排。在主打區：焦點移到第 1 排。 |
| 左方向鍵、右方向鍵 | 在頂端列：選項目。在主打區：選「播放」或「更多資訊」。在詳細頁：換季。 |
| 上方向鍵、下方向鍵 | 在詳細頁：移動選集的焦點。見 4.13 節。 |
| `F5` | 重新讀取這一頁失敗的部分：首頁的分區、詳細頁、搜尋的服務組。其他分區或組有內容時也有作用。 |
| `Q` | 結束程式 |

- 在搜尋頁的輸入框輸入文字時，左方向鍵、右方向鍵、`/`、`Q`、`L` 只作用在輸入框。
- 設定檔選單開啟時，方向鍵移動焦點，`Enter` 選擇。`Esc` 關閉切換選單，`Q` 結束程式。PIN 輸入框開啟時，數字鍵輸入 PIN，`Backspace` 刪除 1 個數字。`Enter` 送出，`Esc` 取消。
- 移除服務的確認畫面開啟時，上方向鍵、下方向鍵換服務。`Enter` 移除，`Esc` 取消。
- 加入服務的畫面開啟時，上方向鍵、下方向鍵移動焦點。`Enter` 加回，`Esc` 關閉。
- 所有服務都移除時，在首頁按 `Enter` 開啟加入服務的畫面。
- 重新登入畫面只接受 2 個按鍵：Enter 重新檢查，`Esc` 取消。
- 直向滑鼠滾輪捲動整頁，不移動焦點。焦點的排捲出畫面時，焦點移到畫面內的排。見 4.12 節「滑鼠滾輪」。
- 點排兩端的箭頭，排捲動 1 頁。見 4.12 節。

## 7. 錯誤訊息與處理

畫面與終端機的訊息如下。訊息文字從程式字串複製。

### 7.1 播放名額已滿（E123）

訊息：

```
同時播放的名額已滿（E123），無法播放。請停止其他裝置上的播放，再按「重試」。名額可能要幾分鐘才會釋放。仍然顯示這則訊息時，請再按一次「重試」。
```

原因：帳號同時播放的數量已達上限。

訊息下方有 2 個按鈕：

| 按鈕 | 動作 |
|---|---|
| `重試（Enter）` | 在同一個視窗再播一次。按 Enter 或點按鈕。 |
| `關閉（Esc）` 或 `返回（Esc）` | 按鈕名稱依模式不同。`omniplay play` 顯示 `關閉（Esc）`，關閉視窗。`omniplay browse` 顯示 `返回（Esc）`，回到詳細頁。 |

處理：

1. 停止其他裝置與瀏覽器上的播放。
2. 按「重試」。

重試的規則：

- 程式先結束失敗的那次播放，再重新取得影片資訊與播放授權。重試不需要重新開啟程式。
- 前一次開始播放後 10 秒內，程式不重送請求。這段時間按鈕顯示剩下的秒數，例如 `重試（7 秒）`。
- 倒數中按「重試」時，程式預約重試。按鈕改成顯示 `7 秒後重試` 這類字樣。倒數結束時，程式自動重試。
- 重試時，畫面顯示「準備播放…」。這時按 `Esc` 取消，見 6.2 節。
- 重試又出現 E123 時，畫面再顯示同一個訊息與按鈕。
- 用 `omniplay play` 時，如果重試失敗，畫面顯示 `無法播放：` 與錯誤訊息。按 `Esc` 關閉視窗。

### 7.2 需要登入

| 訊息 | 處理 |
|---|---|
| `需要登入：找不到登入資料。請先執行 omniplay login netflix，再重新播放。` | 執行 `omniplay login netflix`，再播放一次。 |
| `無法連線到服務，或登入已失效。請檢查網路；仍然失敗時，執行 omniplay login netflix 重新登入。` | 檢查網路。如果網路正常，執行 `omniplay login netflix`。 |
| `無法取得播放授權，無法播放。請確認已登入（omniplay login netflix）並檢查網路，關閉視窗後重新播放。` | 檢查網路。執行 `omniplay login netflix`，再播放一次。 |

`omniplay browse` 與 `omniplay catalog` 找不到登入資料時，印出英文錯誤。錯誤以 `Error: read` 開頭，結尾有 ``(run `omniplay login netflix`)``。這時執行 `omniplay login netflix`。

### 7.3 網路中斷

播放中網路中斷時，程式重試 3 次。3 次都失敗時，程式暫停播放，畫面顯示下列訊息：

```
網路中斷，按播放鍵重試
```

處理：

1. 檢查網路。
2. 網路恢復後，按空白鍵或播放鍵。程式從暫停的位置繼續播放。

開始播放前的網路錯誤：

| 訊息 | 處理 |
|---|---|
| `無法建立播放連線。請檢查網路後重新播放。` | 檢查網路，再播放一次。 |
| `無法開始下載影片。請檢查網路後重新播放。` | 檢查網路，再播放一次。 |
| `取得播放授權逾時，無法播放。請檢查網路連線，關閉視窗後重新播放。` | 檢查網路。關閉視窗，再播放一次。 |

### 7.4 其他錯誤

| 訊息 | 處理 |
|---|---|
| `無法取得影片資訊。請確認影片 id 正確，並檢查網路後重新播放。` | 確認 id 或網址正確。檢查網路，再播放一次。 |
| `這部影片沒有可以播放的串流（需要 H.264 影片與 AAC 音訊）。` | 這部影片不能播放。選別部影片。 |

在 `omniplay browse` 中，播放錯誤的訊息前面加上 `無法播放：`。目錄讀取失敗時，畫面顯示 `載入失敗：` 與「重試（F5）」按鈕。按這個按鈕或 `F5`，程式再讀一次。

### 7.5 Disney+ 的錯誤

| 訊息 | 處理 |
|---|---|
| `同時播放的裝置數已達上限，已停止播放。請先停止其他裝置上的播放，再重新播放。` | 停止其他裝置上的播放，再播放一次。 |
| `這部片在目前所在的地區不能播放，已停止播放。` | 選別部片。 |
| `登入已失效，已停止播放。請執行 omniplay login disney 重新登入，再重新播放。` | 執行 `omniplay login disney`，再播放一次。 |
| `這個方案有廣告，目前不支援。` | 程式只支援沒有廣告的方案。 |
| `目前的方案不能播放這部片。` | 選別部片。 |
| `服務暫時無法使用，已停止播放。請稍後再重新播放。` | 等幾分鐘，再播放一次。登入資料不刪除。 |

- 服務回應的錯誤碼還沒有用真實帳號確認（研究文件 T11）。程式碼的對照表在 `src/disney_play.rs` 的 `ERROR_CODES`。
- 前 3 種訊息可以用 `NFVIEW_FAKE_LICENSE_ERR` 注入，見第 9 節。

## 8. 播放名額注意事項

- 同一個帳號同一時間只播一部。
- 正常結束時，程式歸還 license，名額立刻空出。正常結束包括播完、關閉視窗、按 `Q`、按 1 次 Ctrl-C、SIGTERM。
- 不可用 `kill -9` 結束程式。程式來不及歸還 license，名額會一直占用。這時要等伺服器逾時，名額才會空出。等待期間播放會出現 E123。
- 第 3 次按 Ctrl-C 也不等 license 歸還，結果和 `kill -9` 相同。

## 9. 開發者

下列環境變數用在測試，一般使用不需要設定：

| 環境變數 | 用途 |
|---|---|
| `OMNIPLAY_NO_AUDIO=1` | 不輸出聲音，用系統時鐘播放。舊名稱 `NFVIEW_NO_AUDIO` 仍有效，見 5.3 節。 |
| `NFVIEW_UI_SCRIPT` | 用腳本送出按鍵與操作，給自動測試用 |
| `OMNIPLAY_WINDOW_SIZE=<寬>x<高>` | 設定視窗內部的大小，單位是邏輯像素，例如 `1248x591`。沒有設定時是 1280×720。格式錯誤時不套用，stderr 印 `[ui] window size: invalid <值>`。每個視窗的第 1 格畫面印 1 行 `[ui] window inner=<寬>x<高> ppp=<值>`，寬高是實際的大小。 |
| `NFVIEW_SUB_BOX_LOG=1` | 字幕底框的位置改變時，印出每行底框的矩形，單位是 point。給底框量測用。 |
| `NFVIEW_INJECT_NET_ERR=<start s>:<duration s>[:<scope>]` | 在指定時段讓網路請求失敗。`<scope>` 可用 `all`（預設）、`media`、`msl`、`catalog`、`catalog.netflix`、`catalog.disney`，用逗號分隔。`catalog` 是 Netflix 目錄內部的檢查（含重試）。`catalog.<服務>` 讓該服務的每個目錄讀取失敗，`browse --fake` 也有作用，見 4.8 節。不認得的範圍會印出警告，整個設定不生效。 |
| `NFVIEW_INJECT_DECODE_ERR=<fragment no.,...>` | 讓指定的 fragment 解碼失敗（`test-play`） |
| `NFVIEW_AUDIO_STATS=1` | 每秒印出 1 次音訊訊號強度 |
| `NFVIEW_FAKE_E123=<n>` | 測試內容的前 `<n>` 次播放授權請求直接回傳 E123，不送出請求。只對公開測試內容有作用，例如 `play --fake`、`browse --fake`、`test-play`、`test-seek`。Netflix 影片不受影響。用來測試重試按鈕。 |
| `NFVIEW_FAKE_LICENSE_ERR=disney:<種類>` | 播放授權請求直接回傳錯誤，不送出請求。`<種類>` 是 `quota`（名額已滿）、`region`（地區限制）、`auth`（登入失效）。對 Disney+ 影片與公開測試內容（`test-play`、`test-hls`、`play --fake`）有作用。Netflix 影片不受影響。訊息見 7.5 節。 |

`omniplay play --fake` 播公開測試內容 Sintel，不連到服務，不需要登入。它和 `omniplay play <id>` 用同一個播放畫面，也有 E123 的重試按鈕。進度回報只寫在 log。例如：

```
NFVIEW_FAKE_E123=1 tools/headless.sh ./target/release/omniplay play --fake
```

開發測試只用公開測試內容（Sintel）。開視窗的測試指令要加 `tools/headless.sh` 字首，例如 `tools/headless.sh ./target/release/omniplay test-play 20`。

`NFVIEW_UI_SCRIPT` 的 `shot=<檔案.png>` 把下一個畫面存成 PNG。程式只存自己的畫面，不截桌面。

- 播放畫面的截圖只限公開測試內容，例如 `test-play`、`play --fake`、`browse --fake`。
- 播放服務的影片時，程式拒絕截圖。log 印 `shot refused: not test content`，程式不寫檔。
- 截圖成功時，log 印 `shot saved <路徑> <寬>x<高>`。

下面的例子停在有字幕的畫面，取 2 張截圖。第 1 張有字幕，第 2 張關閉字幕：

```
NFVIEW_UI_SCRIPT='2:key=space;3:seek=11;6:shot=/tmp/a.png;7:key=c;9:shot=/tmp/b.png;10:key=q' \
  tools/headless.sh ./target/release/omniplay test-play 30 --subs tests/fixtures/subs/zh-Hant.vtt
```

`NFVIEW_UI_SCRIPT` 的播放畫面操作：

| 操作 | 動作 |
|---|---|
| `key=<名稱>` | 按 1 個鍵，例如 `space`、`a`、`arrowleft` |
| `menu=panel` | 開啟或關閉音軌與字幕面板，和按鈕相同 |
| `menu=audio`、`menu=subs` | 開啟面板，焦點在音軌欄或字幕欄 |
| `move=<x>,<y>` | 把滑鼠移到這個位置，單位是 point |
| `tap=<x>,<y>` | 把滑鼠移到這個位置，再按 1 下左鍵 |
| `drag=<x>,<y>,<dx>,<dy>` | 把滑鼠移到 `x,y`，按住左鍵，分 10 步移動 `dx,dy`，再放開。單位是 point。測試顯示沒有視窗管理員的指標，所以視窗不會真的移動。log 有 `window drag start`。 |
| `maximize=on`、`maximize=off` | 把視窗最大化或還原。視窗最大化時，`drag=` 不移動視窗，log 有 `window drag skipped (maximized)`，沒有 `window drag start`。 |

`NFVIEW_UI_LAYOUT=1` 時，控制列、字幕位置或 `buffered=` 改變時，log 印 1 行 `[ui] layout`。`bar=` 是控制列與各按鈕的矩形，控制列隱藏時是 `bar=hidden`。`subs=` 是字幕區的矩形，沒有字幕時是 `subs=none`。控制列的項目名稱與 `style=` 的欄位見 `docs/design/UX-STYLE-PLAYER.md` 第 6 節。

`buffered=` 是已緩衝到的時間（秒）。值是影片與音訊中較小的 1 個，沒有音訊時只看影片。還沒有資料時是 `buffered=none`，例如剛跳轉或剛換音軌。進度列用 rgb(211, 211, 211) 畫出 0 到這個時間的部分。
