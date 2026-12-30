## Traditional Chinese. Converted from real Etcher's own human-translated
## `lib/gui/app/i18n/zh-TW.ts` (see docs/I18N.md) wherever a matching
## concept exists there. See zh-CN/main.ftl's own header comment for why a
## missing key here is deliberate, not an oversight.

common-cancel = 取消
common-skip = 跳過
common-ok = 好

confirm-warning = 請注意！
confirm-change-target = 更改目標
confirm-yes-sure = 我確定
confirm-large-drive-title = 您即將格式化一個非常大的磁碟
confirm-large-drive-cta = 您確定所選磁碟不是儲存資料的磁碟嗎？

step-flash-from-file = 從檔案燒錄
step-flash-from-url = 從網址燒錄
step-clone-drive = 再製磁碟
step-select-target = 選擇目標磁碟
step-flash-now = 現在燒錄！
step-change = 更改

result-flash-failed = 燒錄失敗。
result-flash-completed = 燒錄成功！
result-clone-failed = 再製失敗。
result-clone-completed = 再製成功！
result-successful-target = { $count ->
    [one] 燒錄成功
   *[other] 燒錄成功
}
result-failed-target = { $count ->
    [one] 燒錄失敗
   *[other] 燒錄失敗
}
result-flash-another = 燒錄另一目標
result-clone-another = 再製另一目標
result-eta = 預計還需要：{ $eta }

url-modal-title = 使用映像檔網址
url-hint-enter-valid-url = 請輸入正確的網址
url-authentication = 驗證
url-hint-username = 輸入使用者名稱
url-hint-password = 輸入密碼

picker-select-target-title = 選擇目標磁碟
picker-plug-target = 請插入目標磁碟
picker-select-source-title = 選擇來源
picker-plug-source = 請插入要複製的來源磁碟
picker-select-destination-title = 選擇目的地
picker-plug-destination = 請插入目的地磁碟
picker-system-drive-warning = 選擇系統分割區很危險，因為這將會刪除你的系統！
picker-next = 下一步
picker-column-name = 名稱
picker-column-size = 大小
picker-column-location = 位置
picker-hide-system-drives = 隱藏系統磁碟
picker-show-hidden = 顯示 { $count } 個隱藏的磁碟
picker-select-n = 選取 { $count } 個
picker-select-all = 全選
picker-select-drive = 選擇磁碟
picker-disk-images-filter = 系統映像檔格式

settings-title = 軟體設定
settings-error-reporting = 匿名向 balena.io 回報程式錯誤和使用統計資料
settings-auto-update = 自動更新
settings-trim-ext-partitions = 修改原始映像檔上未分配的空間（在 ext 類型分割區中）

error-title = 錯誤
error-generic = 出了點問題

phase-starting = 正在啟動……
phase-decompressing = 正在解壓縮……
phase-flashing = 正在燒錄……
phase-verifying = 正在驗證……
phase-finishing = 正在結束……

confirm-url-fetch-body = Etcher 收到了一個指向此位址的連結請求（{ $method }）：{ $url } 是否繼續？
confirm-url-fetch-continue = 繼續
