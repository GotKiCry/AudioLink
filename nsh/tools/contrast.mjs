// WCAG 2.x contrast check for the AudioLink NSH M0 palette.
// Run: node nsh/tools/contrast.mjs
function channel(hex, i) {
  const v = parseInt(hex.replace("#", "").slice(i, i + 2), 16) / 255;
  return v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
}
function luminance(hex) {
  return 0.2126 * channel(hex, 0) + 0.7152 * channel(hex, 2) + 0.0722 * channel(hex, 4);
}
function ratio(a, b) {
  const la = luminance(a);
  const lb = luminance(b);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

const palettes = {
  light: {
    canvas: "#F2F2F7",
    surface: "#FFFFFF",
    ink: "#000000",
    ink2: "#636366",
    accent: "#0071EC",
    accentOn: "#FFFFFF",
    accentInk: "#0062CE",
    signal: "#1B7F37",
    warn: "#9A5B00",
    danger: "#C62F2A",
  },
  dark: {
    canvas: "#000000",
    surface: "#1C1C1E",
    ink: "#FFFFFF",
    ink2: "#AEAEB2",
    accent: "#0974DF",
    accentOn: "#FFFFFF",
    accentInk: "#3F9EFF",
    signal: "#4CD964",
    warn: "#FFD60A",
    danger: "#FF6961",
  },
};

const pairs = [
  ["ink", "surface"],
  ["ink", "canvas"],
  ["ink2", "surface"],
  ["ink2", "canvas"],
  ["accentInk", "surface"],
  ["accentInk", "canvas"],
  ["accentOn", "accent"],
  ["signal", "surface"],
  ["signal", "canvas"],
  ["warn", "surface"],
  ["warn", "canvas"],
  ["danger", "surface"],
  ["danger", "canvas"],
  ["accent", "surface"],
  ["accent", "canvas"],
];

for (const [mode, t] of Object.entries(palettes)) {
  console.log(`== ${mode} ==`);
  for (const [fg, bg] of pairs) {
    console.log(`${fg} ${t[fg]} on ${bg} ${t[bg]}: ${ratio(t[fg], t[bg]).toFixed(2)}:1`);
  }
}
