"""Where search time goes by stage, and which calling sessions search most."""

import sqlite3
import sys
from pathlib import Path

log = (
    Path(sys.argv[1]) if len(sys.argv) > 1 else Path.home() / ".mash" / "usage.sqlite3"
)
db = sqlite3.connect(f"file:{log}?mode=ro", uri=True)

print("Time per search stage")
for stage, searches, mean_ms, worst_ms in db.execute(
    """
    SELECT json_extract(stage.value, '$.stage'), COUNT(*),
           AVG(json_extract(stage.value, '$.total_us')) / 1000.0,
           MAX(json_extract(stage.value, '$.total_us')) / 1000.0
    FROM calls, json_each(calls.details, '$.search.stages') AS stage
    GROUP BY 1 ORDER BY 3 DESC
    """
):
    print(
        f"  {stage:<18} {searches:>5} searches  {mean_ms:8.1f} ms mean  {worst_ms:8.1f} ms worst"
    )

print("Searches per calling session")
for client, session, searches, viewed in db.execute(
    """
    SELECT client, caller_session, SUM(tool = 'search'), SUM(tool = 'view')
    FROM calls WHERE caller_session IS NOT NULL
    GROUP BY client, caller_session HAVING SUM(tool = 'search') > 0
    ORDER BY 3 DESC, caller_session LIMIT 20
    """
):
    print(f"  {searches:>4} searches  {viewed:>4} views  {client}  {session}")
