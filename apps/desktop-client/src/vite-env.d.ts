/// <reference types="vite/client" />

// Side-effect module that swaps Pixi's generated (eval) code paths for static ones, so Pixi
// runs under a CSP without 'unsafe-eval' (spike S1).
declare module 'pixi.js/unsafe-eval';
