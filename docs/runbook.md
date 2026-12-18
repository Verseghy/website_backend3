# Runbook

Recurring work that is done in the admin itself. Screens, filters and buttons are named as the admin shows them. Work on the servers (deploys, backups, logs) is not here.

This page is the runbook that ADR 0006 asks for, kept in this public repository beside the code it describes, so it changes with the admin (research: DECISIONS R49 (D218)). It names no account, address or password, and an addition never does.

## Start of the school year

Every September, deactivate the accounts of the people who left ([ADR 0006](design/adr/0006-admin-authentication-and-account-lifecycle.md) §7, NEW-10). You need `edit users`, and the „Adminisztrátor” role for the account of another admin.

1. Open „Felhasználók”. With „Szűrő hozzáadása”, add „Szerepkör” and choose „Író”, then add „Utolsó belépés e nap előtt” and enter the first day of the new school year. The list then holds every writer who has not signed in since the summer, so also those who used their account until they left in June.
2. Compare the list with the school's list of staff and with the list of the students who write for the site this year: many writers are students. An account that is on neither list belongs to somebody who left. Somebody on a long leave, or a writer who has not written yet this year, has not signed in either: keep those accounts.
3. Tick the accounts of those who left, and click „Deaktiválás” below the list. Accounts that are already inactive are left as they are. The selection covers one page, so repeat this on the next one.
4. If the message names accounts that were refused, it also says why.
5. Replace the date filter with „Soha nem lépett be” and repeat steps 2 to 4. A new account that still waits for its first sign-in is in this list too. After the move from the old admin, so is everybody who has not signed in to the new one yet, so in the first year decide only by the two lists of step 2.
6. Remove the „Szerepkör” filter and look through the other accounts in the same way, with both date filters in turn.

A deactivated account is signed out everywhere at once and cannot sign in. Its name stays on what it wrote. „Aktiválás”, in its row or on its page, lets the person sign in again with the same password. The activity log („Tevékenységnapló”) has a „Deaktiválás” entry for each account, beside the „Módosítás” entry that every change of an account has, and its „Művelet” filter finds either kind.
