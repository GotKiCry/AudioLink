// AudioLink Android —— 根构建脚本
// 版本矩阵依据：docs/04-tech-stack.md（AGP 9.4.0 / Gradle 9.7.1 / Kotlin 2.4.20）；
// 2026-12-17 旧 Compose UI 删除后不再应用 Kotlin Compose 编译器插件（NSH 是唯一 UI）。
// 约束：compileSdk = 37、targetSdk = 36（ADR-009：升 37 会强制
//       ACCESS_LOCAL_NETWORK 运行时权限，导致局域网收发 EPERM）
plugins {
    id("com.android.application") version "9.1.1" apply false
}
