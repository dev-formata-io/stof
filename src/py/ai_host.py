#
# Copyright 2025 Formata, Inc. All rights reserved.
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#    http://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.
#

# The AiHost library a document gets from doc.ai_provider(name, provider): the @formata/ai package's host adapter
# calls open, next, and close to run a model call with the provider (a function taking the call, a dict, and giving
# its events: a list, or any iterable, like a generator that yields them as they arrive).


class AiHost:
    def __init__(self):
        self.providers = {}
        self.calls = {}
        self.count = 0

    def open(self, name, call):
        provider = self.providers.get(name)
        if provider is None:
            raise ValueError(f"there's no AI provider named '{name}': add it with doc.ai_provider('{name}', provider)")
        events = iter(provider(call))
        self.count += 1
        self.calls[self.count] = events
        return self.count

    def next(self, handle):
        events = self.calls.get(handle)
        if events is None:
            return None
        try:
            return next(events)
        except StopIteration:
            self.calls.pop(handle, None)
            return None
        except BaseException:
            self.calls.pop(handle, None)
            raise

    def close(self, handle):
        events = self.calls.pop(handle, None)
        if events is None:
            return False
        close = getattr(events, 'close', None)
        if close is not None:
            close()
        return True
