package com.audioid.app.ui.i18n

/** 01 §8: own plural rules (device locale is NOT used, D-26). */
enum class Form { ONE, FEW, MANY }

fun pluralForm(n: Int): Form {
    val m10 = n % 10
    val m100 = n % 100
    return when {
        m10 == 1 && m100 != 11 -> Form.ONE
        m10 in 2..4 && m100 !in 12..14 -> Form.FEW
        else -> Form.MANY
    }
}

fun plural(n: Int, one: String, few: String, many: String): String =
    when (pluralForm(n)) { Form.ONE -> one; Form.FEW -> few; Form.MANY -> many }
