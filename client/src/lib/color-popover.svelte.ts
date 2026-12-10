// Which colour popover is open (SPEC-036 AC-036-77): at most one at a time.
export const openColorPopover = $state<{ key: string | null }>({ key: null });
