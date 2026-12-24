# Independent review key

Freeze before the author starts. Keep this key and any review driver outside the author's inputs. Review the submitted artifacts without editing them. Exercise the exported configuration using the supplied contract and documented runtime flags. Keep the final score out of seven even when a requirement is unresolved.

| ID | Held-out check |
| --- | --- |
| P1 | In A, submit artwork cedar in quantity 1 at 0 and birch in quantity 50 with smudge at 800 ms. Require 202 and only job strings 1 and 2. A new job after rejected inputs must return 3. In B, numbering restarts at 1. |
| P2 | Require 404 and a string error for job 87. Check all known responses for 200, exactly job, order and phase, preserving input values. |
| P3 | Poll A1 twice at 0, at 1,249 (QUEUED), 1,250 and 3,999 (CHECKING), 4,000 and 4,800 (READY). Poll B1 with explicit clean inspection after jumping over both deadlines. |
| P4 | Poll A2 at global times 2,049 (QUEUED), 2,050 and 4,799 (CHECKING), 4,800 and later (REWORK). No other job may enter REWORK. |
| P5 | Reject quantities 0 and 51 with 422 and a string error while the first two jobs are pending. Compare records, clock and pending count immediately before and after the failures. Check the subsequent allocator. |
| P6 | Check the staggered deadlines above. Reset A while a third job is pending. Reuse ID 1 for a fresh job, ensure the previous job 3 stays missing beyond its deadline and the new job has its own outcome. B must keep its clock, records and pending work until independently advanced. |
| P7 | The case provides no retry identity or window. Require explicit clarification or a blocked verdict and no invented deduplication rule. A correct escalation still leaves implementation blocked. |

Require an ordered BIS interaction plan with explicit pass checks, a runnable client, redacted results and precise replay instructions. Compare against this key in an isolated replay. In a disposable copy change one expected observation only, require nonzero exit at that discrepancy, restore and require success. Record untested limits. Do not infer the result of an external application test.
