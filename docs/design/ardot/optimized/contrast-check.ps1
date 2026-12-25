# WCAG 2.x 对比度复核脚本（优化稿 token 与关键组合）
# 用法：pwsh docs/design/ardot/optimized/contrast-check.ps1
function Get-Luminance([string]$hex) {
  $h = $hex.TrimStart('#')
  $vals = @(0, 2, 4) | ForEach-Object { [Convert]::ToInt32($h.Substring($_, 2), 16) / 255.0 }
  $lin = $vals | ForEach-Object { if ($_ -le 0.03928) { $_ / 12.92 } else { [Math]::Pow(($_ + 0.055) / 1.055, 2.4) } }
  return 0.2126 * $lin[0] + 0.7152 * $lin[1] + 0.0722 * $lin[2]
}
function Get-Contrast([string]$a, [string]$b) {
  $l1 = Get-Luminance $a
  $l2 = Get-Luminance $b
  $hi = [Math]::Max($l1, $l2)
  $lo = [Math]::Min($l1, $l2)
  return [Math]::Round(($hi + 0.05) / ($lo + 0.05), 2)
}
$pairs = @(
  @('普通文字：muted / card（浅）', '#636366', '#FFFFFF'),
  @('普通文字：muted / canvas（浅）', '#636366', '#F2F2F7'),
  @('普通文字：muted / card（深）', '#AEAEB2', '#1C1C1E'),
  @('普通文字：muted / canvas（深）', '#AEAEB2', '#000000'),
  @('普通文字：primaryFg / primary（浅）', '#FFFFFF', '#0071EC'),
  @('普通文字：primaryFg / primary（深）', '#FFFFFF', '#0974DF'),
  @('普通文字：accentInk / card（浅）', '#0062CE', '#FFFFFF'),
  @('普通文字：accentInk / card（深）', '#3F9EFF', '#1C1C1E'),
  @('状态：signal / card（浅）', '#1B7F37', '#FFFFFF'),
  @('状态：signal / card（深）', '#4CD964', '#1C1C1E'),
  @('状态：warn / card（浅）', '#9A5B00', '#FFFFFF'),
  @('状态：warn / card（深）', '#FFD60A', '#1C1C1E'),
  @('状态：danger / card（浅）', '#C62F2A', '#FFFFFF'),
  @('状态：danger / card（深）', '#FF6961', '#1C1C1E'),
  @('禁用按钮：muted / secondary（浅）', '#636366', '#E5E5EA'),
  @('禁用按钮：muted / secondary（深）', '#AEAEB2', '#2C2C2E'),
  @('旧输入框边界：input / card（浅）', '#D1D1D6', '#FFFFFF'),
  @('旧输入框边界：input / card（深）', '#48484A', '#1C1C1E'),
  @('新控件边界：control-border / card（浅）', '#7C7C82', '#FFFFFF'),
  @('新控件边界：control-border / canvas（浅）', '#7C7C82', '#F2F2F7'),
  @('新控件边界：control-border / secondary（浅）', '#7C7C82', '#E5E5EA'),
  @('新控件边界：control-border / card（深）', '#8E8E93', '#1C1C1E'),
  @('新控件边界：control-border / canvas（深）', '#8E8E93', '#000000'),
  @('新控件边界：control-border / secondary（深）', '#8E8E93', '#2C2C2E'),
  @('选中边框：primary / secondary（浅）', '#0071EC', '#E5E5EA'),
  @('选中边框：primary / accent（浅）', '#0071EC', '#E9E9EE'),
  @('选中边框：primary / accent（深）', '#0974DF', '#2C2C2E'),
  @('选中文字/勾：fg / accent（浅）', '#000000', '#E9E9EE'),
  @('选中文字/勾：fg / accent（深）', '#FFFFFF', '#2C2C2E'),
  @('次级按钮文字：muted / secondary（浅）', '#636366', '#E5E5EA'),
  @('次级按钮文字：muted / secondary（深）', '#AEAEB2', '#2C2C2E'),
  @('胶囊文字：muted / mutedBg（浅）', '#636366', '#EDEDF2'),
  @('胶囊文字：muted / mutedBg（深）', '#AEAEB2', '#242426')
)
foreach ($p in $pairs) {
  "{0} = {1}:1  ({2} on {3})" -f $p[0], (Get-Contrast $p[1] $p[2]), $p[1], $p[2]
}
