/** @type {import('tailwindcss').Config} */

// Tailwind supplies the reset, `sr-only` and `hidden`; the design itself is
// plain CSS in input.css.
module.exports = {
  content: ["./crates/app/src/**/*.rs", "./crates/app/index.html"],
  theme: { extend: {} },
  plugins: [],
};
