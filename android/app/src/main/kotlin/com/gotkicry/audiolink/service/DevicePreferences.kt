package com.gotkicry.audiolink.service

import android.content.Context
import android.os.Build
import org.json.JSONArray
import org.json.JSONObject

data class RecentHost(val id: String, val name: String, val addr: String, val lastConnectedAt: Long)

/** 只在接收连接成功时更新。按身份置顶，保留非默认端口供离线重连。 */
internal fun recentHostsAfterConnect(previous: List<RecentHost>, host: RecentHost): List<RecentHost> {
    val others = previous.filterNot {
        if (it.id.isNotBlank() && host.id.isNotBlank()) {
            it.id.equals(host.id, ignoreCase = true)
        } else {
            it.addr.removeSuffix(":58290").equals(host.addr.removeSuffix(":58290"), ignoreCase = true)
        }
    }
    return (listOf(host) + others).take(5)
}

/** 宿主和 Service 在主线程共享历史缓存，状态轮询不解析 JSON。 */
internal class DevicePreferences(context: Context) {
    private val prefs = context.getSharedPreferences(PeerJitterPolicyPreference.PREFS_NAME, Context.MODE_PRIVATE)

    val deviceName: String
        get() = prefs.getString("device_name", null)?.takeIf { it.isNotBlank() }
            ?: Build.MODEL.orEmpty().ifBlank { "Android" }

    fun rename(name: String) {
        prefs.edit().putString("device_name", name).apply()
    }

    private var cachedJson: String? = null
    private var cachedHosts: List<RecentHost> = emptyList()

    fun history(): List<RecentHost> {
        val json = prefs.getString("receive_history", null)
        if (cachedJson != json) {
            cachedJson = json
            cachedHosts = runCatching {
                val array = JSONArray(json ?: "[]")
                (0 until minOf(5, array.length())).mapNotNull { index ->
                    val entry = array.optJSONObject(index) ?: return@mapNotNull null
                    val addr = entry.optString("addr").trim()
                    if (addr.isEmpty()) return@mapNotNull null
                    RecentHost(entry.optString("id"), entry.optString("name"), addr, entry.optLong("lastConnectedAt"))
                }
            }.getOrDefault(emptyList())
        }
        return cachedHosts
    }

    fun remember(host: RecentHost) {
        val entries = JSONArray()
        for (recent in recentHostsAfterConnect(history(), host)) {
            entries.put(
                JSONObject()
                    .put("id", recent.id)
                    .put("name", recent.name)
                    .put("addr", recent.addr)
                    .put("lastConnectedAt", recent.lastConnectedAt),
            )
        }
        prefs.edit().putString("receive_history", entries.toString()).apply()
    }

    fun clearHistory() {
        prefs.edit().remove("receive_history").apply()
    }
}
