interface BrandMarkProps {
  size?: number;
  className?: string;
}

export function BrandMark({ size = 28, className }: BrandMarkProps) {
  return (
    <svg
      className={className}
      width={size}
      height={size}
      viewBox="0 0 32 32"
      fill="none"
      aria-hidden="true"
      focusable="false"
    >
      <rect width="32" height="32" rx="7" fill="var(--color-accent)" />
      <path
        d="M7.9 20.1c0-2.35 1.82-4.25 4.07-4.25.42-2.95 2.93-5.15 6.03-5.15 3.15 0 5.78 2.22 6.2 5.15 2.02.22 3.55 1.83 3.55 3.9 0 2.18-1.78 3.95-3.98 3.95H11.86c-2.19 0-3.96-1.61-3.96-3.6Z"
        fill="#ffffff"
      />
      <path
        d="M15.9 19.4v-5.7m0 0-2.3 2.1m2.3-2.1 2.3 2.1"
        stroke="var(--color-accent)"
        strokeWidth="1.9"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}
