package com.mobilerclone.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Code
import androidx.compose.material.icons.filled.Save
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TextEditorScreen(
    doc: EditorDocument,
    isSaving: Boolean,
    onContentChange: (String) -> Unit,
    onSave: (closeAfter: Boolean) -> Unit,
    onClose: () -> Unit
) {
    var monospace by remember { mutableStateOf(true) }
    var confirmDiscard by remember { mutableStateOf(false) }

    val attemptClose = {
        if (doc.isDirty) confirmDiscard = true else onClose()
    }

    Scaffold(
        topBar = {
            TopAppBar(
                navigationIcon = {
                    IconButton(onClick = attemptClose) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Close editor")
                    }
                },
                title = {
                    Column {
                        Text(
                            text = if (doc.isDirty) "${doc.fileName} •" else doc.fileName,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            style = MaterialTheme.typography.titleMedium
                        )
                        Text(
                            text = "${doc.remote}:${doc.path}",
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                },
                actions = {
                    IconButton(onClick = { monospace = !monospace }) {
                        Icon(Icons.Default.Code, contentDescription = "Toggle monospace font")
                    }
                    IconButton(onClick = { onSave(false) }, enabled = !isSaving) {
                        Icon(Icons.Default.Save, contentDescription = "Save")
                    }
                }
            )
        }
    ) { padding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding)
                .consumeWindowInsets(padding)
                .imePadding()
        ) {
            if (isSaving) {
                LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
            }
            OutlinedTextField(
                value = doc.content,
                onValueChange = onContentChange,
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f)
                    .padding(12.dp),
                placeholder = { Text("Write your note here…") },
                textStyle = TextStyle(
                    fontFamily = if (monospace) FontFamily.Monospace else FontFamily.Default,
                    fontSize = 14.sp,
                    lineHeight = 20.sp
                )
            )
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 8.dp)
            ) {
                val lines = remember(doc.content) { if (doc.content.isEmpty()) 0 else doc.content.count { it == '\n' } + 1 }
                Text(
                    text = "$lines line(s) • ${doc.content.length} chars",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.weight(1f)
                )
                TextButton(onClick = { onSave(true) }, enabled = !isSaving) {
                    Text("Save & Close")
                }
            }
        }
    }

    if (confirmDiscard) {
        AlertDialog(
            onDismissRequest = { confirmDiscard = false },
            title = { Text("Unsaved changes") },
            text = { Text("Save changes to ${doc.fileName} before closing?") },
            confirmButton = {
                TextButton(onClick = {
                    confirmDiscard = false
                    onSave(true)
                }) { Text("Save") }
            },
            dismissButton = {
                Row {
                    TextButton(onClick = {
                        confirmDiscard = false
                        onClose()
                    }) { Text("Discard", color = MaterialTheme.colorScheme.error) }
                    Spacer(Modifier.width(4.dp))
                    TextButton(onClick = { confirmDiscard = false }) { Text("Cancel") }
                }
            }
        )
    }
}
