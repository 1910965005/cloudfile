interface FolderIconProps {
  size?: number;
  className?: string;
}

/**
 * Solid, flat folder glyph used across all file collections.
 * The color is controlled by the `folder-icon` CSS class / theme token.
 */
export function FolderIcon({ size = 20, className = "" }: FolderIconProps) {
  return (
    <svg
      className={`folder-icon${className ? ` ${className}` : ""}`}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="currentColor"
      aria-hidden="true"
      focusable="false"
    >
      <path d="M2.75 6.4A2.65 2.65 0 0 1 5.4 3.75h4.17c.7 0 1.38.26 1.9.74l1.3 1.18h5.83a2.65 2.65 0 0 1 2.65 2.65v9.28a2.65 2.65 0 0 1-2.65 2.65H5.4a2.65 2.65 0 0 1-2.65-2.65V6.4Z" />
    </svg>
  );
}
