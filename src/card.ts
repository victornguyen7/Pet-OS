import { invoke } from "@tauri-apps/api/core";

// Mirrors Card and Kind in src-tauri/src/rules/cards.rs
export type Card = {
  id: number;
  kind: "drift" | "due" | "tasks" | "submitted" | "page";
  top: string; // beside the camera
  title: string;
  sub: string;
  left: string; // the time left
  late: boolean; // sub is about something overdue
  rows: [name: string, due: string, late: boolean][];
  buttons: { answer: string; text: string }[]; // the first is the main one, except on a page label
  key: string; // on a page label: the app or site it asks about; empty if it is about one page
  guess: string | null; // on a label for one page: the answer to outline
};

/** Rust stores the answer and does what the button says; only a card that still waits is answered, and one about a page
 *  only if it is still about the page with this title. */
export const answerCard = (card: Card, answer: string) =>
  invoke("answer_card", { id: card.id, title: card.title, answer });
