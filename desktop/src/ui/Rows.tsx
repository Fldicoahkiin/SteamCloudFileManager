import { computed, untracked } from "nsh";
import type { JSX } from "nsh/jsx-runtime";

/** One row per item. A row stays and takes the new item when `each` changes, so that what the user opened stays open; for items that keep their places. */
export function Rows<T>(props: { each: T[]; children: (item: () => T, index: number) => JSX.Element }) {
  const count = computed(() => props.each.length);
  const row = (index: number) => {
    // A row that is about to go still reads its item.
    let last = props.each[index]!;
    return props.children(() => (last = props.each[index] ?? last), index);
  };
  return <>{Array.from({ length: count() }, (_, index) => untracked(() => row(index)))}</>;
}
