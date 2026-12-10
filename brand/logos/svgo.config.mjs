// SVGO settings for minifying `cmdr.svg` into the copies we ship over the wire.
// Run through `scripts/regenerate-icons.sh`, never by hand.
//
// `preset-default` keeps the viewBox and `<title>`: SVGO 4 moved `removeViewBox`
// and `removeTitle` out of it. Don't add either. The viewBox is what makes the
// logo scale (width/height are only a default size, so dropping it pins the logo
// to 512 and breaks every consumer that sizes it with CSS), and `<title>` is the
// accessible name when the logo is inlined into a page.
export default {
  multipass: true,
  plugins: ['preset-default'],
}
