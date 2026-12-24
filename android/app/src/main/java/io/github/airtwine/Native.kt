package io.github.airtwine

import android.content.Context

object Native {
    init {
        System.loadLibrary("airtwine_ffi")
    }

    /** iroh reads the DNS servers through Java. Must run before the first link is opened. */
    @JvmStatic
    external fun install(context: Context)
}
