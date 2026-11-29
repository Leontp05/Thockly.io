/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{ts,tsx}"],
  theme: {
    extend: {
      colors: {
        cream: "#FFF6E9",
        paper: "#FFEFD6",
        ink: "#2B2320",
        coral: "#FF6B57",
        sky: "#4DA8FF",
        mint: "#37C99E",
        lemon: "#FFC93C",
        grape: "#9B6BFF",
      },
      boxShadow: {
        sticker: "4px 4px 0 0 #2B2320",
        "sticker-sm": "2px 2px 0 0 #2B2320",
        pressed: "inset 2px 2px 0 0 #2B2320",
      },
      fontFamily: {
        toon: ['"Baloo 2"', '"Comic Sans MS"', "system-ui", "sans-serif"],
      },
    },
  },
  plugins: [],
};
