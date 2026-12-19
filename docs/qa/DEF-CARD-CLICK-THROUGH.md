# qa 報告：DEF-CARD-CLICK-THROUGH

- **Issue：** #385（PR #386）
- **合併 commit：** `6a3efdfe`（0.6.0）。執行檔：用 `git archive` 取出後 build，31325912 bytes。
- **比較：** 前 1 版 `ce4a0246` 的結果取自 `docs/qa/DEF-CARD-HOVER-JANK.md`，假資料與腳本相同。
- **日期：** 2026-12-19
- **執行環境：**
  - 每次用新的暫時 `HOME` 與 4 個 `XDG_*`。
  - 加主 tree 的 `tools/headless.sh`，設 `OMNIPLAY_NO_AUDIO=1` 與 `NFVIEW_UI_LAYOUT=1`。視窗 1280x720。
  - 只用假資料，沒有送服務的請求。
- **假資料：** 和 DEF-CARD-HOVER-JANK 的 qa 相同。「繼續觀看」排第 2 張是 89302（影集，有進度），`delay_ms` 800。
- **腳本：** `1.5:key=enter;4:hover=397,550`，在 t=4.55（展開中）點 1 次，再按 `Q` 結束。

## 結果：PASS

| 點選（展開中，t≈4.6） | 前 1 版（`ce4a0246`） | 新版 | 判定 |
|---|---|---|---|
| A. 277,616（展開中卡片的播放鈕，qa 報告的位置） | 完全展開時開第 0 張的詳細頁（`id=81034`） | `card click eaten row=0 col=1 id=89302 at=277,616 grow=0.67`，卡片照常完全展開 | PASS |
| B. 279,550（2 張海報的交界） | 未測 | `card click eaten ... at=279,550 grow=0.67` | PASS |
| C. 265,560（疊在第 0 張海報上） | 未測 | `card click eaten ... at=265,560 grow=0.66` | PASS |
| D. 330,640（展開中卡片的下半部） | 沒有動作，卡片照常展開 | `card click eaten ... at=330,640 grow=0.67` | PASS |
| E. 800,550（外框外） | — | `card close ... via=leave`，`page=details open id=81016`（點到的海報） | PASS（照原本處理） |

- A～D：log 都沒有 `page=details open` 與 `play`。卡片在 t≈4.72 完全展開（`ms=714`～`716`）。
- A 是 DEF-CARD-HOVER-JANK 的 qa 觀察的位置，前 1 版會開另 1 部的詳細頁。新版不會。

### 完全展開後點播放鈕（F）

- t=5.2 點 260,589（完全展開的播放鈕）。

```
[browse] t=4.730 card open full row=0 col=1 id=89302 ms=716 progress=true episode=false
[browse] t=5.247 card close row=0 col=1 id=89302 via=click
[browse] t=5.247 card play id=89302
[browse] t=7.650 play pick season=2 episode=4 id=89302204 resume=true
[browse] t=8.137 playing id=89302204 title=89302 start_ms=487 attempt=1
[browse] t=9.698 play end id=89302204 via=ended license released report_ms=0 release_ms=5
```

- 照原本開始播放（假資料的目前集），播完 `license released`。沒有 `card click eaten`。

| 驗收項目 | 判定 | 證據 |
|---|---|---|
| 單元測試 | PASS | 引用 `docs/test-reports/.merge-PR-386.log`：`card_click_while_growing` 是 ok。lib `888 passed; 0 failed; 4 ignored` |
| 展開中點選不開詳細頁、不播放 | PASS | A～D |
| 外框外的點選照原本處理 | PASS | E |
| 完全展開後點播放鈕照常播放 | PASS | F |
| log | PASS | 6 次執行的結束碼都是 0，`panic` 0 行 |

## 原始資料

- qa scratchpad 的 `hj/` 下的假資料、腳本與 `hj/logs/ct-*.log`（本機，沒有 commit）。
