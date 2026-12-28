<script setup lang="ts">
// Subtle snowfall & glacial mist ambient layer for main content area.
// Pure CSS animations on compositor-only properties (transform + opacity).
const flakes = [
  { x: 6, size: 3, dur: 15, delay: -2, opacity: 0.42, sway: 12 },
  { x: 13, size: 2, dur: 19, delay: -8, opacity: 0.30, sway: -10 },
  { x: 19, size: 3.5, dur: 17, delay: -14, opacity: 0.48, sway: 15 },
  { x: 25, size: 2.5, dur: 22, delay: -5, opacity: 0.28, sway: -14 },
  { x: 31, size: 3, dur: 14, delay: -11, opacity: 0.40, sway: 8 },
  { x: 38, size: 2, dur: 20, delay: -3, opacity: 0.25, sway: -12 },
  { x: 44, size: 4, dur: 16, delay: -9, opacity: 0.45, sway: 14 },
  { x: 50, size: 2.5, dur: 24, delay: -17, opacity: 0.32, sway: -8 },
  { x: 56, size: 3, dur: 13, delay: -6, opacity: 0.44, sway: 11 },
  { x: 62, size: 2, dur: 18, delay: -12, opacity: 0.26, sway: -15 },
  { x: 68, size: 3.5, dur: 21, delay: -4, opacity: 0.46, sway: 13 },
  { x: 74, size: 2.5, dur: 15, delay: -10, opacity: 0.34, sway: -9 },
  { x: 80, size: 3, dur: 19, delay: -16, opacity: 0.40, sway: 10 },
  { x: 85, size: 2, dur: 23, delay: -7, opacity: 0.24, sway: -13 },
  { x: 90, size: 3.5, dur: 14, delay: -1, opacity: 0.50, sway: 12 },
  { x: 95, size: 2.5, dur: 18, delay: -13, opacity: 0.36, sway: -11 },
  { x: 41, size: 2, dur: 21, delay: -15, opacity: 0.28, sway: 9 },
  { x: 77, size: 4, dur: 16, delay: -6, opacity: 0.42, sway: -14 },
] as const
</script>

<template>
  <div class="ah-frost-backdrop" aria-hidden="true">
    <div class="ah-frost-mist" />
    <div class="ah-frost-flakes">
      <span
        v-for="(flake, i) in flakes"
        :key="i"
        class="ah-frost-flake"
        :style="{
          left: `${flake.x}%`,
          width: `${flake.size}px`,
          height: `${flake.size}px`,
          '--flake-dur': `${flake.dur}s`,
          '--flake-delay': `${flake.delay}s`,
          '--flake-opacity': String(flake.opacity),
          '--flake-sway': `${flake.sway}px`,
        }"
      />
    </div>
  </div>
</template>

<style scoped>
.ah-frost-backdrop {
  position: absolute;
  inset: 0;
  pointer-events: none;
  overflow: hidden;
  z-index: 0;
  contain: strict;
}

/* Keep the workspace still and use the same wash for explicit and system themes. */
.ah-frost-mist {
  height: 220px;
  background: linear-gradient(180deg, var(--accent-soft), transparent);
}
.ah-frost-flakes { display: none; }
</style>
