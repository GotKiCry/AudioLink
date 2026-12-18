//! 按通道/设备抖动策略：双向同步（`SET_JITTER_POLICY`）、LWW 冲突收敛、多 peer 隔离与重连恢复。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;
use std::time::Duration;

use audiolink_engine::{
    DEFAULT_JITTER_MAX_MS, Engine, EngineConfig, MAX_JITTER_MAX_MS, MIN_JITTER_MAX_MS,
    PeerJitterPolicy, STABLE_JITTER_MAX_MS,
};
use audiolink_types::{ErrorCode, NodeId};

async fn start_engine(dir: &std::path::Path, name: &str) -> Arc<Engine> {
    let mut config = EngineConfig::new(name, dir.join(name));
    config.listen = "127.0.0.1:0".parse().unwrap();
    Engine::start(config).await.expect("引擎启动")
}

async fn wait_until<F>(mut check: F, message: &str)
where
    F: FnMut() -> bool,
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if check() {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "等待超时：{message}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn connect_pair(leader: &Arc<Engine>, follower: &Arc<Engine>) -> (NodeId, NodeId) {
    let _leader_accept = leader.spawn_accept_loop();
    let _follower_accept = follower.spawn_accept_loop();
    let leader_id = leader.info().id;
    let follower_id = follower.info().id;
    follower
        .connect(leader.local_addr())
        .await
        .expect("连接对端");
    wait_until(
        || {
            leader.peers().iter().any(|peer| peer.id == follower_id)
                && follower.peers().iter().any(|peer| peer.id == leader_id)
        },
        "双向会话建立",
    )
    .await;
    (leader_id, follower_id)
}

fn peer_policy(engine: &Engine, peer: NodeId) -> PeerJitterPolicy {
    engine
        .peer_jitter_policy(peer)
        .expect("对端应已连接并有策略记录")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn per_peer_jitter_policy_syncs_bidirectionally_and_stays_isolated() {
    let dir = tempfile::TempDir::new().unwrap();
    let center = start_engine(dir.path(), "center").await;
    let left = start_engine(dir.path(), "left").await;
    let right = start_engine(dir.path(), "right").await;
    let center_accept = center.spawn_accept_loop();
    let left_accept = left.spawn_accept_loop();
    let right_accept = right.spawn_accept_loop();
    let center_id = center.info().id;
    let left_id = left.info().id;
    let right_id = right.info().id;

    left.connect(center.local_addr()).await.unwrap();
    right.connect(center.local_addr()).await.unwrap();
    wait_until(
        || {
            center.peers().len() == 2
                && left.peers().iter().any(|peer| peer.id == center_id)
                && right.peers().iter().any(|peer| peer.id == center_id)
        },
        "三端会话建立",
    )
    .await;

    // 新对端默认延迟优先 120 ms，rev=0，无 origin。
    for peer in center.peers() {
        assert_eq!(peer.jitter_max_ms, DEFAULT_JITTER_MAX_MS);
        assert_eq!(peer.jitter_policy_rev, 0);
        assert_eq!(peer.jitter_policy_origin, None);
    }

    // center 只修改 left 通道 → left 同步收到 250 / rev1 / origin=center，right 保持 120。
    let updated = center
        .set_peer_jitter_max_ms(left_id, STABLE_JITTER_MAX_MS)
        .await
        .unwrap();
    assert_eq!(updated.jitter_max_ms, STABLE_JITTER_MAX_MS);
    assert_eq!(updated.rev, 1);
    assert_eq!(updated.origin, Some(center_id));
    wait_until(
        || {
            left.peers().iter().any(|peer| {
                peer.id == center_id
                    && peer.jitter_max_ms == STABLE_JITTER_MAX_MS
                    && peer.jitter_policy_rev == 1
                    && peer.jitter_policy_origin == Some(center_id)
            })
        },
        "left 收到远端同步",
    )
    .await;
    let right_view = right
        .peers()
        .into_iter()
        .find(|peer| peer.id == center_id)
        .unwrap();
    assert_eq!(right_view.jitter_max_ms, DEFAULT_JITTER_MAX_MS);
    assert_eq!(right_view.jitter_policy_rev, 0);
    let right_on_center = center
        .peers()
        .into_iter()
        .find(|peer| peer.id == right_id)
        .unwrap();
    assert_eq!(right_on_center.jitter_max_ms, DEFAULT_JITTER_MAX_MS);

    // 反向：right 修改 center 通道为 180 ms，center 同步、left 那条通道不受影响。
    let custom = 180;
    let updated = right
        .set_peer_jitter_max_ms(center_id, custom)
        .await
        .unwrap();
    assert_eq!(updated.rev, 1);
    assert_eq!(updated.origin, Some(right_id));
    wait_until(
        || {
            center.peers().iter().any(|peer| {
                peer.id == right_id
                    && peer.jitter_max_ms == custom
                    && peer.jitter_policy_rev == 1
                    && peer.jitter_policy_origin == Some(right_id)
            })
        },
        "center 收到 right 的同步",
    )
    .await;
    assert_eq!(peer_policy(&center, left_id).jitter_max_ms, 250);
    assert_eq!(peer_policy(&left, center_id).jitter_max_ms, 250);

    // 越界值在引擎 API 被拒绝，策略不变。
    for invalid in [MIN_JITTER_MAX_MS - 1, MAX_JITTER_MAX_MS + 1] {
        let error = center
            .set_peer_jitter_max_ms(left_id, invalid)
            .await
            .unwrap_err();
        assert_eq!(error.code(), ErrorCode::BadRequest);
        assert!(error.context().contains("jitter_max_ms"));
        assert_eq!(peer_policy(&center, left_id).jitter_max_ms, 250);
    }

    // 未连接/未知对端返回明确错误（不静默成功）。
    let unknown = NodeId::from_bytes([0xAB; NodeId::LEN]);
    let error = center
        .set_peer_jitter_max_ms(unknown, 250)
        .await
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::NoPeer);

    center.shutdown().await;
    left.shutdown().await;
    right.shutdown().await;
    center_accept.abort();
    left_accept.abort();
    right_accept.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_updates_converge_by_revision_then_origin_node_id() {
    let dir = tempfile::TempDir::new().unwrap();
    let first = start_engine(dir.path(), "first").await;
    let second = start_engine(dir.path(), "second").await;
    let (first_id, second_id) = connect_pair(&first, &second).await;

    let first_value = 250u32;
    let second_value = 180u32;
    let (left, right) = tokio::join!(
        first.set_peer_jitter_max_ms(second_id, first_value),
        second.set_peer_jitter_max_ms(first_id, second_value),
    );
    assert_eq!(left.unwrap().rev, 1);
    assert_eq!(right.unwrap().rev, 1);

    let (winner_origin, winner_ms) = if first_id > second_id {
        (first_id, first_value)
    } else {
        (second_id, second_value)
    };
    wait_until(
        || {
            peer_policy(&first, second_id).rev == 1
                && peer_policy(&second, first_id).rev == 1
                && peer_policy(&first, second_id).origin == Some(winner_origin)
                && peer_policy(&second, first_id).origin == Some(winner_origin)
                && peer_policy(&first, second_id).jitter_max_ms == winner_ms
                && peer_policy(&second, first_id).jitter_max_ms == winner_ms
        },
        "同修订冲突按 origin NodeId 大者收敛",
    )
    .await;

    // 收敛后再改：修订 +1 严格大于旧值，两端同步到新值且 origin 变为修改方。
    let next = second.set_peer_jitter_max_ms(first_id, 120).await.unwrap();
    assert_eq!(next.rev, 2);
    assert_eq!(next.origin, Some(second_id));
    wait_until(
        || {
            peer_policy(&first, second_id)
                == PeerJitterPolicy {
                    jitter_max_ms: 120,
                    rev: 2,
                    origin: Some(second_id),
                }
        },
        "更高修订覆盖冲突结果",
    )
    .await;

    first.shutdown().await;
    second.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn persisted_policy_is_reapplied_on_reconnect_and_stale_records_never_regress() {
    let dir = tempfile::TempDir::new().unwrap();
    let center = start_engine(dir.path(), "center").await;
    let remote = start_engine(dir.path(), "remote").await;
    let center_accept = center.spawn_accept_loop();
    let remote_accept = remote.spawn_accept_loop();
    let center_id = center.info().id;
    let remote_id = remote.info().id;

    remote.connect(center.local_addr()).await.unwrap();
    wait_until(
        || {
            center.peers().iter().any(|peer| peer.id == remote_id)
                && remote.peers().iter().any(|peer| peer.id == center_id)
        },
        "首次连接",
    )
    .await;

    let saved = center
        .set_peer_jitter_max_ms(remote_id, STABLE_JITTER_MAX_MS)
        .await
        .unwrap();
    wait_until(
        || peer_policy(&remote, center_id).jitter_max_ms == STABLE_JITTER_MAX_MS,
        "首次同步",
    )
    .await;

    // 断开后重连：新会话默认回到 120/rev0；宿主用持久化记录 apply 后两端恢复 250/rev1。
    center.disconnect(remote_id).await.unwrap();
    wait_until(
        || {
            !center.peers().iter().any(|peer| peer.id == remote_id)
                && !remote.peers().iter().any(|peer| peer.id == center_id)
        },
        "断开完成",
    )
    .await;
    remote.connect(center.local_addr()).await.unwrap();
    wait_until(
        || {
            center.peers().iter().any(|peer| peer.id == remote_id)
                && remote.peers().iter().any(|peer| peer.id == center_id)
        },
        "重连完成",
    )
    .await;
    let fresh = peer_policy(&center, remote_id);
    assert_eq!(fresh.jitter_max_ms, DEFAULT_JITTER_MAX_MS);
    assert_eq!(fresh.rev, 0);

    let applied = center
        .apply_peer_jitter_policy(remote_id, saved)
        .await
        .unwrap();
    assert_eq!(applied, saved);
    wait_until(
        || peer_policy(&remote, center_id) == saved,
        "重连后应用并同步持久化记录",
    )
    .await;

    // 旧盘记录（rev0）不得覆盖已经同步来的更新记录；重复 apply 相等记录不降级。
    let stale = PeerJitterPolicy::new_default(DEFAULT_JITTER_MAX_MS);
    let kept = center
        .apply_peer_jitter_policy(remote_id, stale)
        .await
        .unwrap();
    assert_eq!(kept, saved);
    let kept_again = center
        .apply_peer_jitter_policy(remote_id, saved)
        .await
        .unwrap();
    assert_eq!(kept_again, saved);
    assert_eq!(peer_policy(&center, remote_id), saved);
    assert_eq!(peer_policy(&remote, center_id), saved);

    center.shutdown().await;
    remote.shutdown().await;
    center_accept.abort();
    remote_accept.abort();
}
