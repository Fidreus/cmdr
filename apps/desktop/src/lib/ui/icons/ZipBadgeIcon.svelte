<script lang="ts">
    import type { SVGAttributes } from 'svelte/elements'

    /**
     * A zipped file in full color, the badge on an archive's file icon (`FileIcon`'s openable
     * badge). `andrsrxn:zip` from "andrsrxn/icons" by Andrés Raxón (MIT,
     * https://github.com/andrsrxn/icons), credited in `scripts/check/checks/third-party-vendored.json`.
     * Changed: the body's 20% tint is an opaque fill, the folded corner has a lighter fill of its
     * own, the zipper's handle is filled, the outline is 1.25 wide (from 1.5), and each part takes a
     * `--color-file-badge-*` token, so it ignores `currentColor`: like an OS file icon, it's the same
     * picture in light and dark mode. Spreads `width`/`height`/aria attributes from `Icon` onto the
     * `<svg>`.
     */
    const rest: SVGAttributes<SVGSVGElement> = $props()
</script>

<svg viewBox="0 0 24 24" fill="none" {...rest}>
    <path
        class="body"
        fill-rule="evenodd"
        clip-rule="evenodd"
        d="M11.7 1.7c-3.73.03-5.6.05-6.75 1.22S3.79 5.96 3.79 9.69v4.54c0 3.77 0 5.66 1.17 6.83s3.06 1.17 6.83 1.17h.42c3.77 0 5.66 0 6.83-1.17S20.2 18 20.2 14.23V8.5h-6.79V1.68z"
    />
    <path
        class="fold"
        d="M13.22 2.3v2.46c0 1.89 0 2.83.58 3.42c.59.58 1.53.58 3.42.58h2.48l-3.3-3.3l-.84-.84c-.98-.97-1.46-1.46-2.06-1.75z"
    />
    <path class="zipper" stroke-linecap="round" stroke-width="1.5" d="M8.7 2.3v11.36M7.25 6.12h2.9m-2.9 4.18h2.9" />
    <path
        class="handle"
        stroke-linecap="round"
        stroke-linejoin="round"
        stroke-width="1.25"
        d="M8.7 17.82c-.87 0-1.57-.7-1.57-1.57c0-1.47 1.57-2.6 1.57-2.6s1.58 1.16 1.58 2.6c0 .87-.7 1.57-1.58 1.57"
    />
    <path
        class="outline"
        stroke-linecap="round"
        stroke-linejoin="round"
        stroke-width="1.25"
        d="m17.21 4.77l-.84-.84c-.98-.97-1.46-1.46-2.06-1.75L13.85 2c-.63-.21-1.32-.21-2.69-.21c-3.16 0-4.74 0-5.83.84a4 4 0 0 0-.7.7C3.8 4.4 3.8 5.98 3.8 9.14v5.1c0 3.76 0 5.65 1.17 6.82s3.06 1.17 6.83 1.17h.42c3.77 0 5.66 0 6.83-1.17S20.2 18 20.2 14.23v-3.16c0-1.67 0-2.5-.32-3.24c-.31-.75-.9-1.33-2.1-2.5zM13.22 2.3v2.46c0 1.89 0 2.83.58 3.42c.59.58 1.53.58 3.42.58h2.48"
    />
</svg>

<style>
    .body {
        fill: var(--color-file-badge-fill);
    }

    .fold {
        fill: var(--color-file-badge-fill-light);
    }

    .zipper {
        stroke: var(--color-file-badge-metal);
    }

    .handle {
        fill: var(--color-file-badge-handle);
        stroke: var(--color-file-badge-outline);
    }

    .outline {
        stroke: var(--color-file-badge-outline);
    }
</style>
