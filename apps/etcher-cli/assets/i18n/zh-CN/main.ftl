## Simplified Chinese. Converted from real Etcher's own human-translated
## `lib/gui/app/i18n/zh-CN.ts` (see docs/I18N.md) wherever a matching
## concept exists there. A key with no entry here is deliberately left out,
## not mistranslated: Fluent falls back to `en` for it automatically (same
## behaviour as the old i18next setup) — see docs/I18N.md for the current
## list of English-only strings and why (mostly UI that real Etcher never
## had: clone, usbboot, the update banner, the telemetry consent dialog).

common-cancel = 取消
common-skip = 跳过
common-ok = 好

confirm-warning = 请注意！
confirm-change-target = 更改目标
confirm-yes-sure = 我确定
confirm-large-drive-title = 您即将擦除一个非常大的磁盘
confirm-large-drive-cta = 您确定所选磁盘不是存储磁盘吗？

step-flash-from-file = 从文件烧录
step-flash-from-url = 从在线地址烧录
step-clone-drive = 克隆磁盘
step-select-target = 选择目标磁盘
step-flash-now = 现在烧录！
step-change = 更改

result-flash-failed = 烧录失败。
result-flash-completed = 烧录成功！
result-clone-failed = 克隆失败。
result-clone-completed = 克隆成功！
result-successful-target = { $count ->
    [one] 烧录成功
   *[other] 烧录成功
}
result-failed-target = { $count ->
    [one] 烧录失败
   *[other] 烧录失败
}
result-flash-another = 烧录另一目标
result-clone-another = 克隆另一目标
result-eta = 预计还需要：{ $eta }

url-modal-title = 使用镜像网络地址
url-hint-enter-valid-url = 请输入一个正确的地址
url-authentication = 验证
url-hint-username = 输入用户名
url-hint-password = 输入密码

picker-select-target-title = 选择目标磁盘
picker-plug-target = 请插入目标磁盘
picker-select-source-title = 选择源
picker-plug-source = 请插入要克隆的源磁盘
picker-select-destination-title = 选择目的地
picker-plug-destination = 请插入目的地磁盘
picker-system-drive-warning = 选择系统盘很危险，因为这将会删除你的系统！
picker-next = 下一步
picker-column-name = 名称
picker-column-size = 大小
picker-column-location = 位置
picker-hide-system-drives = 隐藏系统盘
picker-show-hidden = 显示 { $count } 个隐藏的磁盘
picker-select-n = 选定 { $count } 个
picker-select-all = 全选
picker-select-drive = 选择磁盘
picker-disk-images-filter = 系统镜像格式

settings-title = 软件设置
settings-error-reporting = 匿名地向 balena.io 报告运行错误和使用统计
settings-auto-update = 自动更新

error-title = 错误
error-generic = 出了点问题

phase-starting = 正在启动……
phase-decompressing = 正在解压……
phase-flashing = 正在烧录……
phase-verifying = 正在验证……
phase-finishing = 正在结束……

confirm-url-fetch-body = Etcher 收到了一个指向此地址的链接请求（{ $method }）：{ $url } 是否继续？
confirm-url-fetch-continue = 继续
