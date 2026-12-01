/** The AI Office mark from the TopBar artboard: a door frame with four desks, one of them working. */
export function LogoMark(props: { size?: number }) {
  const size = () => props.size ?? 28;
  return (
    <span
      aria-hidden="true"
      style={{
        display: 'inline-flex',
        'align-items': 'center',
        'justify-content': 'center',
        width: `${size()}px`,
        height: `${size()}px`,
        'border-radius': `${Math.round((size() * 8) / 28)}px`,
        background: 'var(--logo-bg)',
        flex: 'none',
      }}
    >
      <svg width={(size() * 18) / 28} height={(size() * 18) / 28} viewBox="0 0 18 18">
        <path
          d="M7.4 15H3V3h12v12h-3.4"
          fill="none"
          stroke="#FFFFFF"
          stroke-width="1.6"
          stroke-linecap="round"
          stroke-linejoin="round"
        />
        <rect x="5.6" y="5.6" width="2.6" height="2.6" rx="0.6" fill="#FFFFFF" />
        <rect x="9.8" y="5.6" width="2.6" height="2.6" rx="0.6" fill="#E3A008" />
        <rect x="5.6" y="9.8" width="2.6" height="2.6" rx="0.6" fill="#FFFFFF" />
        <rect x="9.8" y="9.8" width="2.6" height="2.6" rx="0.6" fill="#FFFFFF" />
      </svg>
    </span>
  );
}
