# qa 報告：DEF-SEEK-SHRINK（Netflix 帳號實測）

- **Issue：** #383（PR #384）
- **合併 commit：** `d214d464`（0.6.0）。執行檔：用 `git archive` 取出後 build，31323416 bytes，和 platform 的報告相同。
- **日期：** 2026-12-19 15:18～15:31
- **租約：** `DEF-SEEK-SHRINK`（lead 發，到 16:07）。每次播放用 `tools/nflease.py run`，一次一部。15:39 歸還。
- **執行環境：** 主 tree 的 `tools/headless.sh`，視窗 1280x720，全螢幕 1920x1080。設 `OMNIPLAY_NO_AUDIO=1`、`NFVIEW_UI_LAYOUT=1`。
- **腳本：**
  - 視窗：t=20～44 秒，每 6 秒按 1 次右鍵，共 5 次。
  - t=48 按 `F` 進全螢幕。
  - 全螢幕：t=52～76 秒，每 6 秒按 1 次右鍵，共 5 次。
  - t=80 按 `F` 離開全螢幕，t=83 按 `Q`。
- **使用者的程序：** `w1A:pBV` 的 `omniplay-dev browse` 在選片畫面，沒有播放。qa 沒有對它送訊號或輸入。

## 結果：PASS

| 驗收項目 | 判定 | 證據 |
|---|---|---|
| 每次跳轉都有 `seek lowres=on` | PASS | 2 部片各 10 次跳轉，`lowres=on` 各 10 行，`lowres=off` 0 行 |
| `[ui] layout video` 的 `rect` 不變 | PASS | 見下表。視窗都是 `0,0,1280,720`，全螢幕都是 `0,0,1920,1080` |
| 跳轉後 0.4 秒截圖，寬度和跳轉前相同 | 改用 log 判定 | omniplay 不截服務的畫面（`shot refused: not test content`），帳號實測也不截圖。lead 同意用 `rect` 判定 |
| 長寬比正確 | PASS | `rect` 的比例 1280/720 = 1920/1080 = 1.778，和主檔 1920x1080 相同 |
| license | PASS | 2 次都是 `license released`。`E123`、`Quota`、`LEASE WARN`、`panic` 0 行 |

### 第 2 部：81697783（低解析度檔 720x480，和使用者回報的情形相同）

- log：`video streams: h264 heights [480, 1080], chosen 1080`、`seek lowres: 720x480 file for the first fragment after a seek (main 1920x1080)`。

| 模式 | `layout video` 的行 | 次數 |
|---|---|---|
| 視窗 | `rect=0,0,1280,720 tex=1920x1080` | 7 |
| 視窗 | `rect=0,0,1280,720 tex=720x480` | 5 |
| 全螢幕 | `rect=0,0,1920,1080 tex=1920x1080` | 6 |
| 全螢幕 | `rect=0,0,1920,1080 tex=720x480` | 5 |

- `tex=720x480` 時，`rect` 和主檔時相同。
- 修正前，720x480 的畫面照 3:2 畫：視窗是 1080x720，全螢幕是 1620x1080，都窄 15.6%（triage 報告的計算）。
- 換回主檔的時間（`seek lowres end`）是 391～1972 ms，10 次都有。

### 第 1 部：81205851（低解析度檔 768x432）

| 模式 | `layout video` 的行 | 次數 |
|---|---|---|
| 視窗 | `rect=0,0,1280,720`，`tex` 是 1920x1080 或 768x432 | 12 |
| 全螢幕 | `rect=0,0,1920,1080`，`tex` 是 1920x1080 或 768x432 | 9 |

- 768x432 本身就是 16:9，所以這部片在修正前也不會變窄。只用來確認流程與 `rect` 不變。
- 第 8 次跳轉沒有 `seek lowres end`。下 1 次跳轉在換回主檔之前發生。

## 其他

- 第 1 部播放前，同一次租約執行 1 次 `catalog home 10 1`：有 `pinot cache: read from models.graphql assignment`，`pinot failed` 與 `pinot errors` 都是 0 行。這是 TD-NF-FETCHMORE-ID（`ec4df2e1`）要確認的項目。
- 同一次租約的網頁版觀察寫在 `docs/qa/NF-OBS-1219.md`。

## 原始資料

- qa scratchpad 的 `ss/seek.sh`、`ss/seek.log`、`ss/seek2.log`（本機，沒有 commit）。
