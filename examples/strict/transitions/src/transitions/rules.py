from .model import Event, State


def step(state: State, event: Event) -> State:
    if event == Event.START:
        return State(True)
    if event == Event.STOP:
        return State(False)
    return state
