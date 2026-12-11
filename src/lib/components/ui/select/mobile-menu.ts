/**
 * Mobile v2 floating menu grammar, shared by `variant="mobile"` select parts and the few custom
 * mobile menus that cannot use the select primitive. Only `--m-*` tokens are used, so menus
 * follow `data-mobile-theme` even when the desktop `dark` class disagrees. Width and item text
 * size stay with each caller; right-hand value triggers align the menu to their end edge.
 * Classes are written out in full so Tailwind can see them.
 */
// Dark: shadows vanish on near-black pages and --m-line is close to --m-elev, so the hairline
// switches to --m-edge (8% white) to keep the panel edge readable over dark cards.
export const MOBILE_MENU_SURFACE_CLASS =
	'rounded-[14px] border border-m-line bg-m-elev p-1 text-m-text shadow-(--m-nav-shadow) m-dark:border-m-edge';

/**
 * 44px touch rows. The select opens with its first row highlighted when nothing is chosen, so the
 * highlight is a quiet neutral tint of --m-text: visible on --m-elev in every theme (dark elev equals
 * --m-fill), and never mistaken for the soft-accent selected row.
 */
export const MOBILE_MENU_ITEM_CLASS =
	'min-h-[44px] rounded-[10px] py-2 pr-9 pl-3 text-[14px] leading-[20px] text-m-text [overflow-wrap:anywhere] data-highlighted:bg-[color-mix(in_srgb,var(--m-text)_6%,transparent)] data-highlighted:text-m-text';

/** Selected row keeps a soft accent background (also while highlighted); the label keeps body colour. */
export const MOBILE_MENU_SELECTED_CLASS =
	'data-selected:bg-m-blue-soft data-selected:text-m-text data-selected:data-highlighted:bg-m-blue-soft';

export const MOBILE_MENU_CHECK_CLASS = 'text-m-blue-text';
