package com.gotkicry.audiolink.service

/**
 * 「延迟/稳定优先热切换」的纯判定：什么时候需要重启音频引擎。
 *
 * 判定两条：
 *   1. **值真变了**（同值重复设置幂等，不重启，避免连点把引擎反复掐断）；
 *   2. **引擎正在运行或启动中**（没在跑就只落盘 + 更新会话镜像，下次 `engineStart` 自然读到新值）。
 *
 * 重启只重建引擎（停止旧引擎 → 用新的抖动上限重新 `engineStart`），不停止前台服务、
 * 不重建 Activity；当前连接与音频流会短暂中断，重启后需要重新连接/协商。
 */
object JitterPriorityHotApply {
    fun shouldRestartEngine(valueChanged: Boolean, engineActive: Boolean): Boolean =
        valueChanged && engineActive
}
