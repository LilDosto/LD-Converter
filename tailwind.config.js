/** @type {import('tailwindcss').Config} */
export default {
  content: [
    "./index.html",
    "./src/**/*.{js,ts,jsx,tsx}",
  ],
  darkMode: "class",
  theme: {
    extend: {
      colors: {
        background: "#070b12",
        surface: "rgba(13, 20, 32, 0.7)",
        surfaceHover: "rgba(22, 33, 50, 0.8)",
        borderSubtle: "rgba(255, 255, 255, 0.08)",
        borderGlow: "rgba(56, 189, 248, 0.35)",
        primary: "#38bdf8",
        accent: "#818cf8",
        success: "#34d399",
        warning: "#fbbf24",
        danger: "#f87171",
      },
      fontFamily: {
        sans: [
          "-apple-system",
          "BlinkMacSystemFont",
          "Segoe UI Variable Display",
          "Segoe UI",
          "Roboto",
          "sans-serif",
        ],
        mono: ["Cascadia Code", "Consolas", "ui-monospace", "monospace"],
      },
      animation: {
        "pulse-glow": "pulseGlow 2.5s ease-in-out infinite",
        "spin-slow": "spin 8s linear infinite",
      },
      keyframes: {
        pulseGlow: {
          "0%, 100%": { opacity: 0.3, transform: "scale(1)" },
          "50%": { opacity: 0.7, transform: "scale(1.04)" },
        },
      },
    },
  },
  plugins: [],
}
