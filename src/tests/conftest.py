import os
import time

import pytest


@pytest.fixture(autouse=True)
def snapshot_timezone():
    # ponytail: snapshots were generated at UTC+5:30 (Results_05AM.csv is named from
    # localtime); real fix = run in UTC and regenerate the snapshots once.
    previous = os.environ.get("TZ")
    os.environ["TZ"] = "Asia/Kolkata"
    time.tzset()
    yield
    if previous is None:
        os.environ.pop("TZ", None)
    else:
        os.environ["TZ"] = previous
    time.tzset()
