package io.github.airtwine

import android.app.Activity
import android.app.LocaleManager
import android.content.Context
import android.content.res.Configuration
import android.os.Build
import android.os.LocaleList
import androidx.core.content.edit
import java.util.Locale

/** The language of this app alone. Android keeps it since version 13, before that it is up to us. */
enum class Language(val tag: String) {
    PHONE(""), TURKISH("tr"), ENGLISH("en");

    /** Closes the screen and opens it again in the other language. */
    fun use(activity: Activity) {
        if (Build.VERSION.SDK_INT >= 33) {
            activity.getSystemService(LocaleManager::class.java).applicationLocales = LocaleList.forLanguageTags(tag)
            return
        }
        prefs(activity).edit(commit = true) { putString("language", tag) }
        apply(activity.applicationContext)
        activity.recreate()
    }

    companion object {
        private fun prefs(context: Context) = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

        fun of(context: Context): Language {
            val tag = if (Build.VERSION.SDK_INT >= 33) {
                context.getSystemService(LocaleManager::class.java).applicationLocales.get(0)?.language
            } else {
                prefs(context).getString("language", null)
            }
            return entries.find { it.tag == tag.orEmpty() } ?: PHONE
        }

        private fun configuration(context: Context): Configuration? {
            if (Build.VERSION.SDK_INT >= 33) return null
            val phone = android.content.res.Resources.getSystem().configuration.locales
            val chosen = of(context)
            val locales = if (chosen == PHONE) phone else LocaleList(Locale.forLanguageTag(chosen.tag))
            LocaleList.setDefault(locales)
            return Configuration().apply { setLocales(locales) }
        }

        /** For the screens. */
        fun wrap(base: Context): Context = configuration(base)?.let(base::createConfigurationContext) ?: base

        /** For everything without a screen, such as notifications. */
        @Suppress("DEPRECATION")
        fun apply(app: Context) {
            val wanted = configuration(app) ?: return
            val all = Configuration(app.resources.configuration).apply { setLocales(wanted.locales) }
            app.resources.updateConfiguration(all, app.resources.displayMetrics)
        }
    }
}
