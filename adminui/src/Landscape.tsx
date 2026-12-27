export default function Landscape() {
  return (
    <svg viewBox="0 0 600 680" preserveAspectRatio="xMidYMid slice" aria-hidden="true">
      <defs>
        <linearGradient id="sky" x2="0" y2="1">
          <stop stopColor="#97c8ba" />
          <stop offset=".55" stopColor="#fff3ce" />
          <stop offset="1" stopColor="#8eb6a3" />
        </linearGradient>
        <pattern id="ripples" width="51" height="12" patternUnits="userSpaceOnUse">
          <path d="M0 3h25m8 6h12" stroke="#f8efd0" strokeOpacity=".46" />
        </pattern>
        <path
          id="pine"
          d="M0 0l-8 15 4-1-10 17 6-1-12 19 9-1-15 22h52L11 48l9 1L8 30l6 1L4 14l4 1z"
        />
      </defs>
      <path fill="url(#sky)" d="M0 0h600v680H0z" />
      <circle cx="377" cy="208" r="85" fill="#fdf5d3" />
      <path
        fill="#fff8dd"
        opacity=".75"
        d="M15 163q85-7 100-20t61 0q15-8 28 1t135 19zM356 241q83-5 102-15t45-3q39-21 65-4t63 22z"
      />
      <g fill="none" stroke="#154f45" strokeWidth="3" strokeLinecap="round">
        <path d="M163 97q16-1 30 13 8-14 28-19m-12 36q9-1 20 8 8-9 18-10M115 109q11 1 17 10 5-6 13-9" />
      </g>
      <path fill="#a3bc9e" d="M0 267l80-43 57 43 37-12 48 19 51-33 64 56 66-7 79-43 118 33v182H0" />
      <path
        fill="#649987"
        d="M0 194q40 9 77 75l43 3 18 26q46 4 65 26t67 24l94 31H0M600 205q-33 22-76 88l-29 2-33 30-39-1-72 56h249"
      />
      <path fill="#f8edc2" d="M0 374h600v306H0z" />
      <path fill="#8bbdaa" d="M0 383h600v297H0z" />
      <path fill="url(#ripples)" d="M0 383h600v297H0z" />
      <path fill="#367968" d="M0 302q120-3 218 74l66 24H0M600 254q-52 14-91 85l-32 8-79 64h202" />
      <path
        fill="#176052"
        d="M0 339q51-1 96 37t110 54l50 14H0M600 331l-34 65q-28 30-82 42t-74 34l-31 8h221"
      />
      <g fill="#194c42">
        <path d="M282 473h63l-13 8h-35zM312 401v68h-29zM317 418l18 51h-18z" />
      </g>
      <path d="M286 487h54m-43 6h23" stroke="#fef2c8" strokeWidth="2" />
      <path fill="#095245" d="M0 396q125 50 192 125l135 64q114-23 273-184v279H0z" />
      <g fill="#0b5145">
        <use href="#pine" transform="translate(78 352) scale(1.8)" />
        <use href="#pine" x="135" y="441" />
        <use href="#pine" transform="translate(508 389) scale(1.7)" />
        <use href="#pine" x="454" y="465" />
      </g>
      <path d="M0 486q121 3 231 106t369-82v170H0z" fill="#073d36" />
      <g fill="#073d36">
        <use href="#pine" transform="translate(20 311) scale(3.7)" />
        <use href="#pine" transform="translate(573 317) scale(3.6)" />
        <use href="#pine" transform="translate(110 453) scale(2.4)" />
      </g>
    </svg>
  )
}
