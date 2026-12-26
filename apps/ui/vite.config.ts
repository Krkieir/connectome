import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    host: "127.0.0.1",
    port: 5173,
    strictPort: true,
  },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (!id.includes("node_modules")) return;
          if (id.includes("highlight.js")) return "hljs";
          if (id.includes("katex")) return "katex";
          if (id.includes("sigma") || id.includes("graphology")) return "graph";
          if (id.includes("react-dom") || id.includes("react/")) return "react";
        },
      },
    },
  },
});
