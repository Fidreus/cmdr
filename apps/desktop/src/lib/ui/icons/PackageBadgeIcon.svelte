<script lang="ts">
    import type { SVGAttributes } from 'svelte/elements'

    /**
     * A taped cardboard box in full color, the badge on a document or app package's file icon
     * (`FileIcon`'s openable badge: `.docx`, `.epub`, `.jar`, `.apk`, and the rest of Settings >
     * Opening files' "Documents and packages"). `iconoven:package` from IconOven by Appic Marketing
     * (MIT, https://iconoven.com/icons), credited in `scripts/check/checks/third-party-vendored.json`.
     * Changed: the box is filled (a lighter top face, a darker right face), the tape runs on down the
     * right face, the outline is 1.25 wide (from 1.5), and each part takes a `--color-file-badge-*`
     * token, so it ignores `currentColor`: like an OS file icon, it's the same picture in light and
     * dark mode. Spreads `width`/`height`/aria attributes from `Icon` onto the `<svg>`.
     */
    const rest: SVGAttributes<SVGSVGElement> = $props()

    const BOX =
        'M20.25 7.65v8.7a1.5 1.5 0 0 1-.8 1.3l-6.55 3.4a2 2 0 0 1-1.8 0l-6.55-3.4a1.5 1.5 0 0 1-.8-1.3v-8.7a1.5 1.5 0 0 1 .8-1.3l6.55-3.4a2 2 0 0 1 1.8 0l6.55 3.4a1.5 1.5 0 0 1 .8 1.3'
</script>

<svg viewBox="0 0 24 24" fill="none" {...rest}>
    <path class="front" d={BOX} />
    <path class="top" d="M4 7.25l6.65-3.35a2.8 2.8 0 0 1 2.7 0L20 7.25l-8 4z" />
    <path class="side" d="M12 11.25l8-4v9.1a1.5 1.5 0 0 1-.8 1.3l-6.3 3.3a2 2 0 0 1-.9.3z" />
    <path class="tape" stroke-linecap="round" stroke-width="1.5" d="M7.75 4.75L16 9.25v3" />
    <g class="outline" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.25">
        <path d={BOX} />
        <path d="m4 7.25l8 4l8-4m-8 4v9" />
    </g>
</svg>

<style>
    .front {
        fill: var(--color-file-badge-box);
    }

    .top {
        fill: var(--color-file-badge-fill-light);
    }

    .side {
        fill: var(--color-file-badge-box-shade);
    }

    .tape {
        stroke: var(--color-file-badge-metal);
    }

    .outline {
        stroke: var(--color-file-badge-outline);
    }
</style>
