def set_frame_rate(rate: int) -> None:
    if rate <= 0:
        raise ValueError(f'Frame rate "{rate}" must be greater than zero.')

    timeline.set_rate(rate)
