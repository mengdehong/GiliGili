import select
import sys

from .. import check_interrupted


def confirm():
    poll = select.poll()
    poll.register(sys.stdin, select.POLLIN)
    while True:
        check_interrupted()
        try:
            ready = poll.poll(250)
        except InterruptedError:
            continue
        except OSError as e:
            raise OSError("读取操作确认") from e
        if ready:
            if not sys.stdin.readline():
                raise EOFError("操作确认前输入已关闭")
            return
