# Meadow Print · Proof jobs

A print shop needs a disposable stand-in for its proofing provider. Use the attached API document. No real files, printer or supplier system is involved.

- P1. A valid new order submitted to POST /proofs returns HTTP 202 and a job number. Assign decimal strings from "1" in each fresh instance. Different orders have different job numbers, even while pending.
- P2. Retrieve a job by number. Its response must include the job number, the exact submitted order and the current phase. A job that does not exist gives HTTP 404.
- P3. A standard job starts QUEUED, enters CHECKING exactly 1,250 milliseconds after submission, then becomes READY at 4,000 milliseconds. Leave it READY afterwards. Use virtual time. Polling alone must never change the phase.
- P4. If the optional inspection parameter is "smudge", follow the same timeline except that the job ends in REWORK. For an explicit "clean" inspection use the standard behavior.
- P5. The supplied contract is mandatory. Reject an order outside the specified quantity range with HTTP 422. It must leave the next job number and pending work unchanged.
- P6. Concurrent jobs may arrive at different times. Their deadlines follow their own submission times. A reset clears all previous work and restarts numbering. It must never affect a second instance.
- P7. Operations would also like duplicate submissions after a timeout to reuse the original job. The team has yet to confirm which orders count as duplicates. Avoid merging two legitimate orders.

Deliver a reusable simulation, automated checks and a report. Flag any business decisions you need. Use the released BIS runtime, local synthetic data and no outside connections.
