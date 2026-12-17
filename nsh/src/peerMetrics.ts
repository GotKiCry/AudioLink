// Pure per-peer telemetry formatting for the Windows connected-device rows.
// Every value comes from that peer's own PeerSnapshot fields; missing streams,
// missing feedback or unknown frame lengths render as an em dash instead of 0.
import { kbpsFromBps, msFromUs, percentFromX100 } from "./format";

export const DASH = "—";

export interface PeerMetricsSource {
  streaming: boolean;
  sending: boolean;
  frameMs: number;
  metricsAvailable: boolean;
  bufferFrames: number;
  rttUs: number;
  jitterP95Us: number;
  lossPctX100: number;
  bitrateBps: number;
  bufferLevelUs: number;
  underruns: number;
  plcCount: number;
  lateDrops: number;
  e2eLatencyUs: number;
}

export interface PeerMetricValues {
  /** Whether loss/buffer/underruns have a live source for this peer. */
  available: boolean;
  rtt: string;
  loss: string;
  /** Buffer depth in frames; null when no stream/feedback/frame length. */
  bufferFrames: number | null;
  /** Buffer level in ms; null when zero or unavailable. */
  bufferMs: string | null;
  underruns: string;
  jitterP95: string;
  e2e: string;
  plc: string;
  lateDrops: string;
  bitrate: string;
  frameLength: string;
}

export function peerMetricValues(peer: PeerMetricsSource): PeerMetricValues {
  const streaming = peer.streaming;
  const available = streaming && peer.metricsAvailable;
  const bufferFrames =
    available && peer.frameMs > 0 && Number.isFinite(peer.bufferFrames)
      ? Math.max(0, Math.round(peer.bufferFrames))
      : null;
  return {
    available,
    rtt: streaming && peer.rttUs > 0 ? msFromUs(peer.rttUs) : DASH,
    loss: available ? percentFromX100(peer.lossPctX100) : DASH,
    bufferFrames,
    bufferMs:
      available && peer.bufferLevelUs > 0 ? msFromUs(peer.bufferLevelUs) : null,
    underruns: available ? `${peer.underruns}` : DASH,
    jitterP95:
      available && peer.jitterP95Us > 0 ? msFromUs(peer.jitterP95Us) : DASH,
    e2e: available && peer.e2eLatencyUs > 0 ? msFromUs(peer.e2eLatencyUs) : DASH,
    plc: available ? `${peer.plcCount}` : DASH,
    lateDrops: available ? `${peer.lateDrops}` : DASH,
    bitrate:
      streaming && peer.bitrateBps > 0 ? kbpsFromBps(peer.bitrateBps) : DASH,
    frameLength: streaming && peer.frameMs > 0 ? `${peer.frameMs} ms` : DASH,
  };
}
