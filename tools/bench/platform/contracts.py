from dataclasses import dataclass
from typing import Protocol

from ..core.metrics import ProcessIdentity, ProcessSample


@dataclass
class ProcessTree:
    roots: list[ProcessIdentity]
    members: list[ProcessIdentity]


class ProcessTreeSampler(Protocol):
    def observe(self) -> ProcessTree: ...
    def sample(self, tree: ProcessTree) -> list[ProcessSample]: ...
