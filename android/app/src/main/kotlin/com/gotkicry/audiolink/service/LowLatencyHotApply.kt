package com.gotkicry.audiolink.service

/**
 * 「低延迟档热切换」的纯判定：什么时候需要重启音频引擎。
 *
 * 为什么不把判定直接写在 `AudioLinkService.setLowLatency` 的 if 里：
 * 与 [LowLatencyDefaults] 同一条纪律 —— 会出错的判断要在纯 JVM 上可测。
 * 判定只有两条：
 *   1. **值真变了**（同值重复设置幂等，不重启，避免连点开关把引擎反复掐断）；
 *   2. **引擎正在运行或启动中**（没在跑就只落盘 + 更新会话镜像，下次 `engineStart` 自然读到新值）。
 *
 * 重启只重建引擎（停止旧引擎 → 用新帧长重新 `engineStart`），不停止前台服务、
 * 不重建 Activity；当前连接与音频流会短暂中断，重启后需要重新连接/协商。
 */
object LowLatencyHotApply {
    fun shouldRestartEngine(valueChanged: Boolean, engineActive: Boolean): Boolean =
        valueChanged && engineActive
}
