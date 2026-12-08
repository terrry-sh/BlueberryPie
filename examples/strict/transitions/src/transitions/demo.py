from .model import Event, State
from .rules import step


initial: State = State(False)
started: State = step(initial, Event.START)
stopped: State = step(started, Event.STOP)
