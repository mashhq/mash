import sys
from pathlib import Path

# The parity harness lives in connector-sdk/parity (a sibling package of
# the SDK's src layout); make it importable for the harness unit tests.
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
