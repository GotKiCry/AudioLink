// Per-device telemetry block shown inside each connected-device row. Reads
// only the peer's own PeerSnapshot fields; values render from that peer's
// metric source and show "—" when the stream/feedback/frame length is absent.
import { Text, View } from "nsh";
import { t } from "nsh/i18n";
import { type } from "../design";
import { DASH, peerMetricValues, type PeerMetricsSource } from "../peerMetrics";

export interface PeerDisplay extends PeerMetricsSource {
  idShort: string;
  idHex: string;
  name: string;
  addr: string;
  state: string;
  isLoopback: boolean;
}

/** Buffer depth in frames plus the equivalent ms, or "—" when unknown. */
export function bufferText(peer: PeerMetricsSource): string {
  const values = peerMetricValues(peer);
  if (values.bufferFrames == null) return DASH;
  if (values.bufferMs) {
    return t("devices.metric_buffer_both", {
      frames: `${values.bufferFrames}`,
      ms: values.bufferMs,
    });
  }
  return t("devices.metric_buffer_frames", {
    frames: `${values.bufferFrames}`,
  });
}

/** Secondary device info line: fingerprint, address, direction, bitrate, frame. */
export function peerMetaText(peer: PeerDisplay): string {
  const values = peerMetricValues(peer);
  const parts = [peer.idShort, peer.addr];
  if (peer.streaming) {
    parts.push(
      t(peer.sending ? "devices.direction_send" : "devices.direction_receive"),
    );
  }
  parts.push(t("devices.meta_bitrate", { value: values.bitrate }));
  parts.push(t("devices.meta_frame", { value: values.frameLength }));
  return parts.join(" · ");
}

/** Screen-reader summary of one device's own telemetry. */
export function peerSummaryText(peer: PeerDisplay, name: string): string {
  const values = peerMetricValues(peer);
  return t("a11y.device_summary", {
    name,
    rtt: values.rtt,
    loss: values.loss,
    buffer: bufferText(peer),
    underruns: values.underruns,
  });
}

export function PeerMetricsBlock(props: {
  peer: PeerMetricsSource & { idShort: string };
  idPrefix?: string;
}) {
  return (
    <View
      class="gap-1.5"
      testID={`${props.idPrefix ?? "peer-metrics"}-${props.peer.idShort}`}
    >
      <View class="grid grid-cols-2 md:grid-cols-4 gap-2">
        <Each
          of={[
            {
              id: "rtt",
              label: t("devices.metric_rtt"),
              value: peerMetricValues(props.peer).rtt,
            },
            {
              id: "loss",
              label: t("devices.metric_loss"),
              value: peerMetricValues(props.peer).loss,
            },
            {
              id: "buffer",
              label: t("devices.metric_buffer"),
              value: bufferText(props.peer),
            },
            {
              id: "underruns",
              label: t("devices.metric_underruns"),
              value: peerMetricValues(props.peer).underruns,
            },
          ]}
          key={(cell) => cell.id}
        >
          {(cell) => (
            <View
              class="gap-0.5"
              testID={`${props.idPrefix ?? "peer-metrics"}-cell-${props.peer.idShort}-${cell().id}`}
            >
              <Text class="text-muted-foreground" style={type("footnote")}>
                {cell().label}
              </Text>
              <Text
                class="tabular-nums font-semibold"
                classList={{
                  "text-muted-foreground": cell().value === DASH,
                  "text-foreground": cell().value !== DASH,
                }}
                style={type("headline")}
              >
                {cell().value}
              </Text>
            </View>
          )}
        </Each>
      </View>
      <Text class="text-muted-foreground tabular-nums" style={type("footnote")}>
        {t("devices.metric_detail", {
          jitter: peerMetricValues(props.peer).jitterP95,
          e2e: peerMetricValues(props.peer).e2e,
          plc: peerMetricValues(props.peer).plc,
          late: peerMetricValues(props.peer).lateDrops,
        })}
      </Text>
    </View>
  );
}
