import { Canvas, cleanup, effect, reduceMotion, signal, token } from "nsh";

export interface SignalRibbonProps {
  /** Whether a real audio stream is flowing; drives the color and motion. */
  live: boolean;
  /** Real capture/playout peak (linear 0..1) from the latest core snapshot. */
  level: number;
  /** Height in points. */
  height: number;
  /** Screen-reader label; the canvas is a meaningful image of the audio state. */
  label: string;
}

/**
 * Signal Ribbon: the single signature element of the AudioLink console.
 * A mono waveform band in the "signal" token. Paused or silent streams stay
 * flat and quiet; the amplitude follows the real sample peak from the core's
 * capture/playout meters. Motion stops when the stream is not flowing, when
 * the level is silent, or when the system asks for reduced motion.
 */
export function SignalRibbon(props: SignalRibbonProps) {
  const phase = signal(0);

  effect(() => {
    if (!props.live || props.level <= 0.0005 || reduceMotion()) return;
    const timer = setInterval(() => phase.update((n) => (n + 1) % 100000), 90);
    cleanup(() => clearInterval(timer));
  });

  return (
    <Canvas
      class="w-full"
      style={{ height: props.height }}
      role="image"
      accessibilityLabel={props.label}
      draw={(cx, { width, height }) => {
        const live = props.live;
        const level = Math.max(0, Math.min(1, props.level));
        const p = phase();
        const signalColor = token("signal");
        const quietColor = token("muted-foreground");
        const hairline = token("border");

        cx.clearRect(0, 0, width, height);

        const mid = height / 2;
        cx.strokeStyle = hairline;
        cx.lineWidth = 1;
        cx.beginPath();
        cx.moveTo(0, mid);
        cx.lineTo(width, mid);
        cx.stroke();

        const count = Math.max(28, Math.floor(width / 9));
        const step = width / count;
        const barWidth = Math.max(2, Math.min(4, step * 0.42));
        const moving = live && level > 0.0005 && !reduceMotion();

        for (let i = 0; i < count; i += 1) {
          const u = i / (count - 1);
          const edges = Math.min(1, Math.min(u * 9, (1 - u) * 9));
          let amplitude: number;

          if (live && level > 0.0005) {
            const a = Math.sin(u * 23.0 + p * 0.37);
            const b = Math.sin(u * 7.3 - p * 0.21);
            const c = Math.sin(u * 51.0 + p * 0.11);
            const shape = moving ? a * 0.55 + b * 0.35 + c * 0.1 : a * 0.55 + b * 0.35;
            amplitude = (0.06 + 0.62 * level * Math.abs(shape)) * edges;
          } else {
            amplitude = 0.025 + 0.012 * Math.abs(Math.sin(u * 40.0));
          }

          const barHeight = Math.max(barWidth, amplitude * height * 0.72);
          const x = i * step + step / 2 - barWidth / 2;
          const y = mid - barHeight / 2;

          cx.fillStyle = live ? signalColor : quietColor;
          cx.globalAlpha = live ? 0.92 : 0.55;
          cx.beginPath();
          cx.roundRect(x, y, barWidth, barHeight, barWidth / 2);
          cx.fill();
        }

        cx.globalAlpha = 1;
      }}
    />
  );
}
