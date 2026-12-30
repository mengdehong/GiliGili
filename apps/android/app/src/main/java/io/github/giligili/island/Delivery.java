package io.github.giligili.island;

import java.util.List;

final class Delivery {
    enum Route { LIVE, MEDIA, STANDARD }

    enum Scene {
        PLAYBACK(Route.MEDIA, Route.STANDARD),
        TRANSFER(Route.LIVE, Route.STANDARD),
        STATUS(Route.STANDARD);

        final List<Route> routes;
        Scene(Route... routes) { this.routes = List.of(routes); }
    }

    @FunctionalInterface
    interface Attempt {
        boolean publish(Route route);
    }

    private record Displayed(Scene scene, Object state) {}
    private Displayed displayed;

    void update(Scene scene, Object state, Attempt attempt) {
        Displayed next = new Displayed(scene, state);
        if (next.equals(displayed)) return;
        for (Route route : scene.routes) {
            try {
                if (!attempt.publish(route)) continue;
                displayed = next;
                return;
            } catch (RuntimeException | LinkageError unavailable) {
                if (route == Route.STANDARD) throw unavailable;
            }
        }
    }

    void clear() { displayed = null; }
}
