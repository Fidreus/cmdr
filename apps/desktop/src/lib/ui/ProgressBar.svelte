<script lang="ts">
    const {
        value,
        size = 'md',
        ariaLabel,
        ariaValuetext,
        animated = true,
        instant = false,
    }: {
        /** 0–1, or `null` when the total is unknown: an indeterminate (busy) bar with no value. */
        value: number | null
        size?: 'sm' | 'md'
        ariaLabel?: string
        /** The amount shown beside the bar ("1.2 GB of 3 GB"), so a screen reader says it
         *  too, and not only the percentage. */
        ariaValuetext?: string
        /** Whether the bar is MOVING. The shimmer says "something is happening",
         *  so a bar that's halted (a paused operation) passes `false` and sits
         *  still. Reduced motion drops the sweep regardless. */
        animated?: boolean
        /** Follow the value with no width transition. A source that ticks every few milliseconds
         *  (a burst of chunks) retargets a transition faster than it can run, and the bar crawls
         *  far behind the number beside it; a bar like that moves directly. */
        instant?: boolean
    } = $props()

    const indeterminate = $derived(value === null)
    // ARIA: an indeterminate progressbar carries no value attributes at all, so a reader says "busy".
    const percent = $derived(value === null ? undefined : Math.min(100, Math.round(value * 100)))
    const fillStyle = $derived(value === null ? undefined : `width: ${String(Math.min(100, value * 100))}%`)
</script>

<div
    class="track {size}"
    role="progressbar"
    aria-valuenow={percent}
    aria-valuemin={indeterminate ? undefined : 0}
    aria-valuemax={indeterminate ? undefined : 100}
    aria-label={ariaLabel}
    aria-valuetext={ariaValuetext}
>
    <div class="fill" class:animated={animated && !indeterminate} class:indeterminate class:instant style={fillStyle}></div>
</div>

<style>
    .track {
        flex: 1;
        min-width: 0;
        background: var(--color-progress-track);
        overflow: hidden;
    }

    /* The Safari 15.4 floor's guard (`scripts/vite-webkit-css-floor.ts`): every engine with contrast
       themes reads it. */
    @supports (forced-color-adjust: none) {
        .track {
            forced-color-adjust: var(--color-forced-adjust);
        }
    }

    .track.sm {
        height: var(--spacing-progress-height-sm);
        border-radius: var(--radius-progress-sm);
    }

    .track.md {
        height: var(--spacing-progress-height-md);
        border-radius: var(--radius-progress-md);
    }

    .fill {
        position: relative;
        height: 100%;
        background: var(--color-progress-fill);
        border-radius: inherit;
        transition: width 0.15s ease-out;
        overflow: hidden;
    }

    .fill.instant {
        transition: none;
    }

    /* The sweep is decoration on top of the width, so it goes away entirely
       under reduced motion — and on any bar the caller says isn't moving. */
    @media (prefers-reduced-motion: no-preference) {
        .fill.animated::after {
            content: '';
            position: absolute;
            inset: 0;
            background: linear-gradient(
                45deg,
                transparent 20%,
                color-mix(in oklch, var(--color-accent), white 30%) 50%,
                transparent 80%
            );
            background-size: 200% 100%;
            animation: shimmer 2.5s infinite linear;
        }
    }

    /* Unknown total: a short segment glides across the track. Under reduced motion it holds
       still as a faint full-width fill, which still reads "working" without claiming an amount. */
    .fill.indeterminate {
        width: 100%;
        background: color-mix(in oklch, var(--color-progress-fill) 40%, transparent);
    }

    @media (prefers-reduced-motion: no-preference) {
        .fill.indeterminate {
            width: 35%;
            background: var(--color-progress-fill);
            animation: indeterminate-slide 1.4s infinite ease-in-out;
        }
    }

    @keyframes indeterminate-slide {
        from {
            transform: translateX(-100%);
        }
        to {
            transform: translateX(290%);
        }
    }

    @keyframes shimmer {
        from {
            background-position: 200% 0;
        }
        to {
            background-position: -200% 0;
        }
    }
</style>
