/** @type {import('tailwindcss').Config} */
module.exports = {
  darkMode: 'class',
  content: [
    "./src/**/*.{rs,html,yav,rsx,yavml}",
    "./public/**/*.{html,js}",
    "../../crates/yav-ui/src/**/*.rs",
  ],
  theme: {
    extend: {
      fontFamily: {
        sans: ['Inter', 'Geist', '-apple-system', 'BlinkMacSystemFont', 'Segoe UI', 'sans-serif'],
        mono: ['JetBrains Mono', 'Geist Mono', 'ui-monospace', 'SFMono-Regular', 'Menlo', 'monospace'],
      },
      boxShadow: {
        'saas': '0 1px 2px 0 rgba(15, 23, 42, 0.04), 0 8px 24px -6px rgba(15, 23, 42, 0.06)',
        'saas-lg': '0 2px 4px 0 rgba(15, 23, 42, 0.04), 0 18px 40px -12px rgba(79, 70, 229, 0.14)',
      },
    },
  },
  plugins: [],
}
