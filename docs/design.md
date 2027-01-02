# Pet Agent: Design

Dec 31, 2026 · agreed look for the first version · behavior is in `spec.md`

**Drawings:** [Pet Agent: notch vision](https://www.figma.com/design/ih8OBcGcERbORBgTwmmcjz) in Figma. The page "Notch vision" is current and has a clickable demo; start at the frame "1 Resting". The page "First look (old)" is history. If this file and Figma disagree, this file wins.

## The idea

A pet that lives in your notch, keeps you focused, and makes sure nothing due slips by.

- **Quiet first.** At rest it is a small black strip. It never sits on something you want to click.
- **One thing at a time.** A card asks one question or makes one reminder, with one main button.
- **Color is light, not paint.** Everything is black. The only color comes from a soft light along the lower edge, and it has a meaning.
- **Still a pet.** The pixel slime from Study Pet stays the only playful thing on screen, so everything around it can be plain.

## Color

### Surfaces and text

| Name | Value | Used for |
| --- | --- | --- |
| Black | `#000000` | Notch, cards, app window. Pure black, so it joins the camera |
| Section | white at 6.5% | Boxes inside the app |
| Control | white at 12% | Second buttons, labels |
| Picked | white at 20%, 1 px white border at 55% | The pet's best guess |
| Divider | white at 10% | Lines between rows |
| Text | `#F5F7FB` | Titles, numbers, button text |
| Text, second rows | `#D9DFEA` | Less urgent tasks |
| Text, quiet | `#9AA6BA` | Dates, notes, section titles |
| Text, due | `#F2BE78` | Anything due today |
| Text, overdue | `#FFA08C` | Anything overdue, always with the word "Overdue" |
| Main button | `#F3F6FC` with `#0A0E17` text | One per card |

### Light

Two soft ovals centered just below the lower edge: the first left of the middle, the second to the right. Each fades from the strength below to nothing.

| Light | First | Second | Meaning |
| --- | --- | --- | --- |
| Calm | `#3B6CF0` at 66% | `#7A5CF0` at 50% | Resting, asking, welcoming back |
| Needs you | `#E0703C` at 60% | `#7E4BD6` at 55% | Something is due, a drift, a card is waiting |

The resting strip uses 72% and 60%, because it is so thin. The app window uses 36% and 30%, 144 high, because any text can be scrolled over it. The light never carries meaning alone: the text always says it too.

### Modes

| Mode | On black |
| --- | --- |
| Study | `#6FA5F5` |
| Work | `#F08A5D` |
| Relax | `#4CC596` |
| Life | `#B794E8` |
| Private | `#C9D1DE` |
| Unknown | `#5C6577` |

Always shown with the mode's name: unknown is only 3.2 to 1 on a section, and less over the light.

**The heatmap** gets brighter with more hours: `#2766BD`, `#3987E5`, `#6DA7EC`, `#B7D3F6` for mostly Study, `#A8431A`, `#D95926`, `#EA8A61`, `#F6C4AD` for mostly Work, and the Control gray for nothing.

## Type

Inter, shipped with the app so that it works offline. `src/font.css` is the one place that names it. Numbers that change use figures of equal width.

| Use | Size and weight |
| --- | --- |
| Big number in the app | 36 semibold |
| Day title | 28 semibold |
| Time left on a card | 26 medium |
| Card title | 21 semibold; 19 for a page's name |
| Buttons, rows, notes | 14; main button semibold, others medium |
| Text beside the camera | 13 medium |
| Timeline hours | 12 |

## Notch shape

Sizes are in points, measured on the author's 14-inch MacBook Pro (screen 1512 wide, notch 32 high). The app must ask macOS for the real notch size, not use these numbers.

| State | Width | Height | Lower corners |
| --- | --- | --- | --- |
| Resting, waiting | 281: the notch and 48 on each side | 34 | 15 |
| Page label | 560 | 186 | 32 |
| Tasks left | 560 | 280, for three tasks and "+4 more"; 252 for three; 176 for one | 32 |
| Due soon, "Did you submit it?" | 560 | 176 | 32 |
| Small drift card, from the notch | 420 | 176 | 32 |
| Welcome back | 300 | 82 | 24 |
| Drift card, in the middle of the screen | 420 | 156 | 30 on all four |

- **Shoulders:** where the shape meets the top of the screen it curves outward, 10 on each side, in addition to the widths above.
- **Edge:** a 1 px line inside the shape, from nothing at the top to white at 24% at the bottom.
- **Shadow:** none in the app. The drawings have one under open cards (18 down, 44 blur, black at 34%), but the window is exactly as big as the black shape, so that clicks beside it reach the app below.
- **Behind the camera:** nothing is drawn in the middle of the top 32 points.

## Pet

The slime is a 24 by 16 pixel grid, from Study Pet's `open.svg`, `closed.svg` and `headphones.svg`. Draw it only at 1.5, 3 or 11 times that size, so its pixels stay sharp.

| Where | Size |
| --- | --- |
| Notch, and the top of every card | 36 × 24 |
| App, streak box | 72 × 48 |
| Middle of the screen | 264 × 176 |

## Cards

Content is 24 from the sides. The first row is beside the camera: the pet on the left, a few words on the right.

| Card | Beside the camera | Body | Buttons |
| --- | --- | --- | --- |
| Tasks left | "3 tasks left" | The most urgent task large, when it is due, and the time left on the right; the others below a line | **Start Homework 5**, Remind me at 8 PM |
| Page label | "What is this page for?" | The page's name, the site, and the guess in words: "Looks like work to me." | Work, Study, Relax, Life, all the same width |
| Drift | No strip; the card floats above the pet | "5 minutes on YouTube", then "Due tonight at 11:59 PM: Homework 5" | **Back to Homework 5**, I'm on a break |
| Drift, after 2 minutes | Nothing | The same card, from the notch | The same |
| Due soon | "Due soon" | The task, when it is due and what it needs, and the time left on the right | **Start Homework 5**, Remind me later |
| Did you submit it? | "Did you submit it?" | The task, and when it was due | **Yes**, Not yet |
| Welcome back | The pet and "Nice, you're back." below the camera | | None |
| Waiting | The pet, then an amber dot and the number waiting | | The whole strip brings the card back |
| Resting | The pet, then a ring that fills toward the daily goal | | The whole strip opens the app |

Buttons are 36 high, mode labels 40, with 8 between them, and their ends are round.

- **Long names** stay on one line and end in "…", also in the main button. The time left, the due time and the second button are never cut.
- **Light:** warm for tasks left, due soon and a drift; calm for a question. With a card waiting the strip is warm.
- **Tasks left** shows three tasks at most, then "+4 more" with how many of those are overdue; the words beside the camera count them all. What is due today comes first, then what is overdue, the newest first: "Overdue: yesterday at 5:00 PM", and "Overdue: was due yesterday at 5:00 PM" under a large title, without a time left. At 8 PM its second button is "Remind me later".
- **A drift without a task to go back to** has only "I'm on a break", as a second button.
- **A page label about a whole app or site** asks "What is this site for?", then "I'll remember your answer for the whole site.", and has no guess.
- **The day's random page** has no guess either: "What was this page for?", then the site and the day, "GitHub, yesterday".

**Not drawn yet:** the glance, headphones, looking away, and what a trouble state looks like. They follow the rules above.

## App window

1180 × 685, corners 20, black with the calm light and a 1 px line of white at 12% around it, so that it ends somewhere on a dark desktop. No title bar: the red, yellow and green buttons stand on the black, and the top edge moves the window. Views at the top, in the middle: Day, Tasks, Wrap up, Settings. Only Day was drawn; the others use its parts.

**Day,** two columns, 720 and 380 wide with 16 between:

| Left | Right |
| --- | --- |
| "4h 30m of study and work", the bar of modes and its key | Streak, with the pet |
| Timeline of the day | Left to do |
| Apps and sites, in two columns | Pages to label |
| Pages today | |

Above both columns: the date with "Right now I'm ...", then, only when there is one, "On a break" with "End the break", and "Waiting for you": every card with its buttons, the amber dot of the notch beside the title.

- **Timeline:** a lane for each mode of the day, with its name on the left, so it can be read without the colors. It starts at the whole hour before the first stretch and ends at the one after the last, also past midnight; seven hours at most are written below it. No app or site is named in it.
- **Left to do:** five tasks in the order of the "Tasks left" card, then undated ones, then "+4 more". A click shows the task in Tasks, where it is ticked. Tasks that are gone from their source are only in Tasks.
- **Pages today:** the newest first, five and then "+12 more". Each has its name, then its site, its time and its mode in words ("Study, a guess", "Life, you said"), and the four modes as buttons. The one it has now looks picked; one click changes it.
- **A day without anything** shows "0m" and one sentence, without an empty timeline.

| View | Left, 720 | Right, 380 |
| --- | --- | --- |
| Tasks | Quick add, then the list, Today or All | Today's schedule |
| Wrap up | The heatmap, then the picked day with Day's own parts | How it is counted, and sound |
| Settings | Imports, courses, what the pet has learned (answers, pages you labeled, whether the classifier is in use), permissions | Starting, streak, focus keeper, sounds, pet |

- **Size:** at least 560 × 420. When the two columns do not fit, also because the text is larger, the right one goes below the left; the schedule goes above the tasks. Wider than 1180, the content stays as wide and in the middle.
- **One thing scrolls:** the open view, as a whole. The views' names stay.
- **Boxes:** the Section color, corners 20, 24 from the sides, 16 between them. What you type in or pick from has a border of white at 40% and no fill.
- **Long names** take a second line here. Only a card's buttons end in "…", because the whole name is beside them.
- **Focus** is a ring in `#8DB6F7`. Nothing in this window moves by itself, so Reduce Motion changes nothing.

**Light version: maybe later, not now.** The app could be light, or follow the Mac's setting. The frame "7 The app" is a light drawing in an earlier style, kept for that day. The notch and cards stay black either way, to match the camera.

## Motion

| Moment | Movement | Time |
| --- | --- | --- |
| A card opens | The strip grows down and out from the notch; the content fades in after it | 350 ms, soft spring |
| A card closes or shrinks | The content fades, then the shape goes back up | 220 ms |
| Drift | The pet hops from the notch to the middle | 500 ms |
| Back | The pet hops home | 350 ms |
| A nudge | The pet rocks 3 times, then holds still; again in the middle and when it is back in the notch | 3.6 s |
| "Welcome back" | The pet hops 6 times | 2.4 s |
| Sound starts | The pet bobs 6 times, then only wears its headphones | 5.4 s |

No movement goes on without an end: one that does keeps macOS drawing, which cost up to half a processor core.

A new event can interrupt any movement, and buttons work before it ends. With Reduce Motion on, everything fades for 150 ms and the pet does not hop; the black goes once the words on it have faded. These times are a starting point, to be tuned in the real app.

## Words

- Say the thing first: "MATH 101 Homework 5", then "Due tonight at 11:59 PM".
- Buttons say what happens: "Start Homework 5", not "OK".
- A guess sounds like a guess: "Looks like work to me."
- Never about the user's worth, intelligence or appearance. The voices Gentle, Sassy and Roast stay, and change only the drift and welcome lines.

## Accessibility

- Every button has a name for VoiceOver and can be reached in the app without the notch.
- Color is always paired with words.
- In the app window, measured over the brightest spot of its light: quiet text in a box 4.5 to 1, white on a button 7.3, due text 6.6, overdue 5.7.
- Text contrast on black: quiet text 8.5 to 1, due text 12.4 to 1. The hardest case, white on a second button over the brightest warm light, is about 5.1 to 1. The target is at least 4.5 to 1.
